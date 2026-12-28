// SPDX-License-Identifier: GPL-3.0-or-later

//! The editor's authoring operations on an opened asset document (`TOOLS-52`). Each applies the
//! editor's rule from the Rust authoring layer where it owns one (Move whole site
//! `site_move`, vertices and rectangles `surface_edit`, the arc helper `route_arc`, Edit this
//! route `car_route_to_pin`, unique names `edits::unique_name`) and otherwise the editor
//! document command's rule as written in `nodes/asset_document/commands.rs` (waypoints, exit,
//! stand, new access points and surfaces, deletion and renaming), with the same refusals.
//! Field edits write the typed value at the position fields' 0.1 mm. Each op is
//! O(document size), once per command.

use super::document::Asset;
use crate::assets::asset::geometry::{clamp_driveway_to_street_edge, is_valid};
use crate::assets::authoring::edits::unique_name;
use crate::assets::authoring::{site_move, surface_edit};
use serde_json::{Value, json};
use std::collections::HashSet;

type Op = Result<String, String>;

// To the position fields' 0.1 mm, without f64 noise or a `-0`.
fn mm(value: f64) -> f64 {
    (value * 10_000.0).round() / 10_000.0 + 0.0
}

// A forward to the editor's 0.001 (`_vector3_to_array(forward, 0.001)`, Godot's `snappedf`), so
// a quarter turn is an exact cardinal and the file is the editor's.
fn snapped_forward(x: f64, z: f64) -> Value {
    let snap = |v: f64| (v / 0.001 + 0.5).floor() * 0.001 + 0.0;
    json!([snap(x), 0.0, snap(z)])
}

fn list<'a>(params: &'a mut Value, key: &str) -> &'a mut Vec<Value> {
    if !params[key].is_array() {
        params[key] = json!([]);
    }
    params[key].as_array_mut().expect("set to an array above")
}

fn names(entries: &[Value]) -> HashSet<String> {
    entries
        .iter()
        .map(|e| e["name"].as_str().unwrap_or_default().to_owned())
        .collect()
}

/// The index of the entry of `key` named `name`, or given as `#<index>` (0-based).
pub(super) fn find(params: &Value, key: &str, name: &str) -> Result<usize, String> {
    let entries = params[key].as_array().map(Vec::as_slice).unwrap_or_default();
    if let Some(index) = name.strip_prefix('#').and_then(|i| i.parse::<usize>().ok()) {
        return (index < entries.len())
            .then_some(index)
            .ok_or_else(|| format!("No {} #{index}", singular(key)));
    }
    let matches: Vec<usize> = (0..entries.len())
        .filter(|&i| entries[i]["name"].as_str().map(str::trim) == Some(name.trim()))
        .collect();
    match matches.as_slice() {
        [index] => Ok(*index),
        [] => Err(format!("No {} named '{name}'", singular(key))),
        _ => Err(format!("Several {}s are named '{name}': use #<index>", singular(key))),
    }
}

fn singular(key: &str) -> &'static str {
    match key {
        "anchors" => "access point",
        "site_surfaces" => "surface",
        _ => "mesh part",
    }
}

fn number(value: &Value) -> f64 {
    value.as_f64().unwrap_or(0.0)
}

/// Move whole site (`move_site`): every part, access point, surface vertex and waypoint by
/// `dx`, `dz` (a Driveway along its street edge), refused naming what would leave the lot.
pub(super) fn move_site(asset: &mut Asset, dx: f64, dz: f64) -> Op {
    let moved = site_move::move_site(asset.params(), &asset.part_bounds, dx, dz)?;
    let params = asset.params_mut();
    for (part, position) in list(params, "mesh_parts").iter_mut().zip(&moved.parts) {
        part["position"] = json!(position);
    }
    for (anchor, moved) in list(params, "anchors").iter_mut().zip(&moved.anchors) {
        anchor["position"] = json!(moved.position);
        for (key, route) in [("route_in", &moved.route_in), ("route_out", &moved.route_out)] {
            if let Some(route) = route {
                anchor[key] = json!(route);
            }
        }
    }
    for (surface, vertices) in list(params, "site_surfaces").iter_mut().zip(&moved.surfaces) {
        surface["vertices"] = json!(vertices);
    }
    if !moved.beds.is_empty() {
        for (bed, [min, max]) in list(params, "grave_beds").iter_mut().zip(&moved.beds) {
            (bed["min"], bed["max"]) = (json!(min), json!(max));
        }
    }
    for (key, moved) in [("pile_bed", moved.pile), ("pull_over", moved.pull_over)] {
        if let Some([min, max]) = moved {
            let bed = &mut params[key];
            (bed["min"], bed["max"]) = (json!(min), json!(max));
        }
    }
    Ok(format!("moved the whole site by {dx} m, {dz} m"))
}

/// The lot's size in zoning cells (the Footprint fields).
pub(super) fn set_lot(asset: &mut Asset, width: u16, depth: u16) -> Op {
    if width == 0 || depth == 0 {
        return Err("A lot is at least one cell each way".into());
    }
    let params = asset.params_mut();
    params["lot_width_cells"] = json!(width);
    params["lot_depth_cells"] = json!(depth);
    Ok(format!("set the lot to {width} x {depth} cells"))
}

/// The Yard hedge field and its edges (`[building.yard_hedge]`): `kind` `clipped`
/// (or an old size: `low`, `medium`, `tall`) or `none` (no hedge), `edges` the lot edges it lines (all four when empty).
pub(super) fn set_yard_hedge(asset: &mut Asset, kind: &str, edges: &[String]) -> Op {
    if kind != "none" && crate::assets::asset::YardHedgeKind::from_name(kind).is_none() {
        return Err(format!("Unknown yard hedge '{kind}': clipped or none"));
    }
    if let Some(edge) = edges
        .iter()
        .find(|edge| crate::assets::asset::LotEdge::from_name(edge).is_none())
    {
        return Err(format!("Unknown lot edge '{edge}': front, back, left or right"));
    }
    let zoned = matches!(
        crate::assets::authoring::kind(asset.params()),
        "residential" | "commercial" | "industrial"
    );
    if kind != "none" && !zoned {
        return Err("Only a zoned building lays a yard hedge".into());
    }
    let params = asset.params_mut();
    params["yard_hedge"] = json!(kind);
    params["yard_hedge_edges"] = if edges.is_empty() || kind == "none" {
        Value::Null
    } else {
        json!(edges)
    };
    Ok(if kind == "none" {
        "removed the yard hedge".into()
    } else {
        format!("set the yard hedge to {kind}")
    })
}

/// The bed a log landing's stock stands on (`[building.pile_bed]`, `ECON-82`): the rectangle and
/// the full and the low stack's props, or none.
pub(super) fn set_pile_bed(asset: &mut Asset, bed: Option<([f64; 4], [&str; 2])>) -> Op {
    let params = asset.params_mut();
    let Some(([x0, z0, x1, z1], [stack, low])) = bed else {
        if let Some(object) = params.as_object_mut() {
            object.remove("pile_bed");
        }
        return Ok("removed the pile bed".into());
    };
    let (min, max) = ([x0.min(x1), z0.min(z1)], [x0.max(x1), z0.max(z1)]);
    params["pile_bed"] = json!({"min": min, "max": max, "stack": stack, "low": low});
    Ok(format!("set the pile bed to {min:?} .. {max:?}"))
}

/// The strip a truck called to a log landing stands on (`[building.pull_over]`, `ECON-82`), or
/// none.
pub(super) fn set_pull_over(asset: &mut Asset, strip: Option<[f64; 4]>) -> Op {
    let params = asset.params_mut();
    let Some([x0, z0, x1, z1]) = strip else {
        if let Some(object) = params.as_object_mut() {
            object.remove("pull_over");
        }
        return Ok("removed the pull-over".into());
    };
    let (min, max) = ([x0.min(x1), z0.min(z1)], [x0.max(x1), z0.max(z1)]);
    params["pull_over"] = json!({"min": min, "max": max});
    Ok(format!("set the pull-over to {min:?} .. {max:?}"))
}

/// The inspector's upgrade family field (`asset_set`, `DEM-02`): the levels of one family
/// replace each other; an empty name leaves the asset without a family.
pub(super) fn set_asset_set(asset: &mut Asset, family: &str) -> Op {
    let family = family.trim();
    asset.params_mut()["asset_set"] = json!(family);
    Ok(if family.is_empty() {
        "removed the upgrade family".into()
    } else {
        format!("set the upgrade family to {family}")
    })
}

/// The inspector's type change (`authoring::conversion`): the fields of other types are cleared.
/// `profile` binds the economy profile in the same edit, since a type that needs one is refused
/// without it.
pub(super) fn set_type(asset: &mut Asset, target: &str, service: &str, profile: Option<&str>) -> Op {
    let mut converted = crate::assets::authoring::conversion(asset.params(), target, service)?;
    *asset.params_mut() = converted["document"].take();
    if let Some(profile) = profile {
        asset.params_mut()["economy_profile"] = json!(profile.trim());
    }
    Ok(format!("set the type to {target}"))
}

/// Mark or unmark surface `name` as a setback drive or walk (`BUILD-05`): the checkbox writes
/// `setback = true` or removes the key.
pub(super) fn set_setback(asset: &mut Asset, name: &str, on: bool) -> Op {
    let index = find(asset.params(), "site_surfaces", name)?;
    let surface = &mut list(asset.params_mut(), "site_surfaces")[index];
    if on {
        surface["setback"] = json!(true);
    } else if let Some(object) = surface.as_object_mut() {
        object.remove("setback");
    }
    Ok(format!("{} surface #{index} as setback", if on { "marked" } else { "unmarked" }))
}

/// A surface's material (`material`): paving or a planting kind.
pub(super) fn set_material(asset: &mut Asset, name: &str, material: &str) -> Op {
    if !matches!(material, "asphalt" | "concrete")
        && crate::assets::asset::YardPlantKind::from_name(material).is_none()
    {
        return Err("Unsupported surface material".into());
    }
    let index = find(asset.params(), "site_surfaces", name)?;
    list(asset.params_mut(), "site_surfaces")[index]["material"] = json!(material);
    Ok(format!("set surface #{index} to {material}"))
}

/// A new surface of `material` (the editor's create: named after its material, made unique),
/// laid as the rectangle of corners `a` and `b`, optionally renamed and marked setback.
pub(super) fn add_surface(
    asset: &mut Asset,
    material: &str,
    a: [f64; 2],
    b: [f64; 2],
    name: Option<&str>,
    setback: bool,
) -> Op {
    if !matches!(material, "asphalt" | "concrete")
        && crate::assets::asset::YardPlantKind::from_name(material).is_none()
    {
        return Err("Unsupported creation type".into());
    }
    let vertices = surface_edit::rectangle(a, b, asset.lot_half())?;
    let params = asset.params_mut();
    let surfaces = list(params, "site_surfaces");
    let mut used = names(surfaces);
    let base = name.unwrap_or(material).trim();
    if base.is_empty() {
        return Err("Name cannot be empty".into());
    }
    if name.is_some() && used.contains(base) {
        return Err("That name is already in use".into());
    }
    let name = unique_name(base, &mut used);
    let mut entry = json!({"name": name, "material": material, "vertices": vertices});
    if setback {
        entry["setback"] = json!(true);
    }
    surfaces.push(entry);
    Ok(format!("added surface '{name}' (#{})", surfaces.len() - 1))
}

/// Set rectangle: surface `name`'s outline becomes the rectangle of corners `a` and `b`.
pub(super) fn set_rectangle(asset: &mut Asset, name: &str, a: [f64; 2], b: [f64; 2]) -> Op {
    let index = find(asset.params(), "site_surfaces", name)?;
    let vertices = surface_edit::rectangle(a, b, asset.lot_half())?;
    list(asset.params_mut(), "site_surfaces")[index]["vertices"] = json!(vertices);
    Ok(format!("set surface #{index} to the rectangle {a:?} .. {b:?}"))
}

fn vertices(surface: &Value) -> Vec<[f64; 2]> {
    surface["vertices"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|p| [number(&p[0]), number(&p[1])])
        .collect()
}

/// Vertex `vertex` of surface `name` set to `point`; the others stay exactly as authored.
pub(super) fn set_vertex(asset: &mut Asset, name: &str, vertex: usize, point: [f64; 2]) -> Op {
    let index = find(asset.params(), "site_surfaces", name)?;
    let lot = asset.lot_half();
    let surface = &mut list(asset.params_mut(), "site_surfaces")[index];
    surface_edit::set_vertex(&vertices(surface), vertex, point, lot)?;
    surface["vertices"][vertex] = json!(point);
    Ok(format!("set vertex {vertex} of surface #{index}"))
}

/// Insert a vertex after `after` (the edge's context menu), or delete one: the outline must stay
/// a simple polygon of at least three vertices.
pub(super) fn edit_vertex(
    asset: &mut Asset,
    name: &str,
    vertex: usize,
    insert: Option<[f64; 2]>,
) -> Op {
    let index = find(asset.params(), "site_surfaces", name)?;
    let surface = &mut list(asset.params_mut(), "site_surfaces")[index];
    let mut points = surface["vertices"].as_array().cloned().unwrap_or_default();
    if vertex >= points.len() {
        return Err("Vertex no longer exists".into());
    }
    match insert {
        Some(point) => points.insert(vertex + 1, json!(point)),
        None => {
            points.remove(vertex);
        }
    }
    let check: Vec<[f32; 2]> = points
        .iter()
        .map(|p| [number(&p[0]) as f32, number(&p[1]) as f32])
        .collect();
    if !is_valid(&check) {
        return Err("A yard needs at least three vertices and a non-intersecting polygon".into());
    }
    surface["vertices"] = Value::Array(points);
    Ok(format!(
        "{} vertex {} of surface #{index}",
        if insert.is_some() { "inserted" } else { "deleted" },
        if insert.is_some() { vertex + 1 } else { vertex }
    ))
}

/// Surface `name` moved whole by `dx`, `dz` (a drag of the polygon), at 0.1 mm, refused as a
/// vertex edit is when it leaves the lot.
pub(super) fn move_surface(asset: &mut Asset, name: &str, dx: f64, dz: f64) -> Op {
    let index = find(asset.params(), "site_surfaces", name)?;
    let lot = asset.lot_half();
    let surface = &mut list(asset.params_mut(), "site_surfaces")[index];
    let mut moved: Vec<[f64; 2]> = vertices(surface)
        .into_iter()
        .map(|[x, z]| [mm(x + dx), mm(z + dz)])
        .collect();
    // `set_vertex` checks the lot and the outline on the whole moved polygon.
    let last = moved.len().saturating_sub(1);
    let point = *moved.get(last).ok_or("A surface has no vertices")?;
    moved = surface_edit::set_vertex(&moved, last, point, lot)?;
    surface["vertices"] = json!(moved);
    Ok(format!("moved surface #{index} by {dx} m, {dz} m"))
}

/// Delete one mesh part, access point or surface by name (`delete`).
pub(super) fn remove(asset: &mut Asset, key: &str, name: &str) -> Op {
    let index = find(asset.params(), key, name)?;
    if key == "mesh_parts"
        && let Some(sources) = asset.state["sources"].as_array_mut()
        && index < sources.len()
    {
        sources.remove(index);
    }
    if key == "mesh_parts" && asset.part_bounds.len() >= index * 6 + 6 {
        asset.part_bounds.drain(index * 6..index * 6 + 6);
    }
    list(asset.params_mut(), key).remove(index);
    Ok(format!("removed {} #{index}", singular(key)))
}

/// The Colour schemes panel's "Remove override" (`colour_schemes.gd`): every material override
/// naming part `part` removed from scheme `scheme`, or from every scheme, as that button pressed
/// on each. A part deleted while overrides name it no longer exports ("targets missing part"),
/// so its overrides go in the same batch. Refused when no override names the part.
pub(super) fn remove_override(asset: &mut Asset, part: &str, scheme: Option<&str>) -> Op {
    let schemes = asset
        .params_mut()
        .pointer_mut("/appearance/schemes")
        .and_then(Value::as_array_mut)
        .ok_or("The asset has no colour schemes")?;
    if let Some(id) = scheme
        && !schemes.iter().any(|s| s["id"] == id)
    {
        return Err(format!("No colour scheme '{id}'"));
    }
    let mut removed = Vec::new();
    for entry in schemes.iter_mut().filter(|s| scheme.is_none_or(|id| s["id"] == id)) {
        let id = entry["id"].as_str().unwrap_or_default().to_owned();
        if let Some(overrides) = entry["overrides"].as_array_mut() {
            let before = overrides.len();
            overrides.retain(|o| o["part"] != part);
            if overrides.len() < before {
                removed.push(id);
            }
        }
    }
    if removed.is_empty() {
        return Err(format!("No material override names part '{part}'"));
    }
    Ok(format!("removed the material override of '{part}' from {}", removed.join(", ")))
}

/// Rename one entry (`rename`): not the main entrance, non-empty and unique among its kind.
pub(super) fn rename(asset: &mut Asset, key: &str, name: &str, new_name: &str) -> Op {
    let index = find(asset.params(), key, name)?;
    let entries = list(asset.params_mut(), key);
    if entries[index]["anchor_type"] == "entrance" {
        return Err("This action is not available for the complete selection".into());
    }
    let new_name = new_name.trim();
    if new_name.is_empty() {
        return Err("Name cannot be empty".into());
    }
    if entries
        .iter()
        .enumerate()
        .any(|(i, e)| i != index && e["name"].as_str() == Some(new_name))
    {
        return Err("That name is already in use".into());
    }
    entries[index]["name"] = json!(new_name);
    Ok(format!("renamed {} #{index} to '{new_name}'", singular(key)))
}

/// A new access point of `kind` with the editor's defaults (`new_anchor`: width 2.5 parking,
/// 3.5 loading bay, 3 driveway and loading door; length 5 or 8; class car, freight for a loading
/// bay or door; facing the frontage), named after its kind (made unique) or `name`.
fn new_anchor(kind: &str, forward: &Value) -> Value {
    let mut entry = json!({"anchor_type": kind, "name": if kind == "entrance" { "main" } else { kind },
        "position": [0.0, 0.0, 0.0], "forward": forward});
    if kind != "entrance" {
        entry["width_m"] = json!(match kind {
            "parking" => 2.5,
            "loading_bay" => 3.5,
            _ => 3.0,
        });
        let freight = matches!(kind, "loading_bay" | "loading_door");
        entry["vehicle_class"] = json!(if freight { "freight" } else { "car" });
    }
    if kind == "parking" || kind == "loading_bay" {
        entry["length_m"] = json!(if kind == "parking" { 5.0 } else { 8.0 });
    }
    entry
}

/// What a new or changed access point takes besides its position.
#[derive(Default)]
pub(super) struct AnchorFields {
    pub(super) name: Option<String>,
    pub(super) yaw: Option<f64>,
    pub(super) width: Option<f64>,
    pub(super) length: Option<f64>,
    pub(super) class: Option<String>,
}

/// Add an access point of `kind` at `[x, z]` (a Driveway onto its street edge, facing in).
pub(super) fn add_anchor(asset: &mut Asset, kind: &str, at: [f64; 2], fields: &AnchorFields) -> Op {
    if !matches!(kind, "entrance" | "driveway" | "parking" | "loading_bay" | "loading_door") {
        return Err("Unsupported creation type".into());
    }
    let params = asset.params().clone();
    let anchors = params["anchors"].as_array().cloned().unwrap_or_default();
    if kind == "entrance" && anchors.iter().any(|a| a["anchor_type"] == "entrance") {
        return Err("Select the existing main entrance instead".into());
    }
    let forward = params.get("frontage_forward").cloned().unwrap_or(json!([0.0, 0.0, 1.0]));
    let mut entry = new_anchor(kind, &forward);
    if kind != "entrance" {
        let mut used = names(&anchors);
        let base = fields.name.as_deref().unwrap_or(kind).trim().to_owned();
        if fields.name.is_some() && used.contains(&base) {
            return Err("That name is already in use".into());
        }
        entry["name"] = json!(unique_name(&base, &mut used));
    }
    list(asset.params_mut(), "anchors").push(entry);
    let index = asset.params()["anchors"].as_array().map_or(0, Vec::len) - 1;
    let rest = AnchorFields {
        name: None,
        yaw: fields.yaw,
        width: fields.width,
        length: fields.length,
        class: fields.class.clone(),
    };
    if let Err(error) = set_anchor(asset, &format!("#{index}"), Some(at), &rest) {
        list(asset.params_mut(), "anchors").pop();
        return Err(error);
    }
    let name = asset.params()["anchors"][index]["name"].as_str().unwrap_or_default().to_owned();
    Ok(format!("added {kind} '{name}' (#{index})"))
}

/// Change access point `name`: its position (`[x, z]` at 0.1 mm; a Driveway onto its street
/// edge, facing in, as a drag places it), yaw (the editor's yaw field: snapped to a cardinal
/// within 4°, forward `(sin, 0, cos)`; not for a Driveway), width, length and vehicle class.
/// Refused, naming it, when it or its painted footprint would leave the lot (the editor's field
/// clamps it instead).
pub(super) fn set_anchor(
    asset: &mut Asset,
    name: &str,
    at: Option<[f64; 2]>,
    fields: &AnchorFields,
) -> Op {
    let index = find(asset.params(), "anchors", name)?;
    let params = asset.params().clone();
    let [hx, hz] = asset.lot_half();
    let mut anchor = params["anchors"][index].clone();
    let kind = anchor["anchor_type"].as_str().unwrap_or_default().to_owned();
    if let Some(width) = fields.width {
        if !(width.is_finite() && width > 0.0) {
            return Err("A width must be greater than zero".into());
        }
        anchor["width_m"] = json!(width);
    }
    if let Some(length) = fields.length {
        if !(length.is_finite() && length > 0.0) {
            return Err("A length must be greater than zero".into());
        }
        anchor["length_m"] = json!(length);
    }
    if let Some(class) = &fields.class {
        let bay = kind == "loading_bay";
        if !matches!(class.as_str(), "car" | "freight" | "service") && !(bay && class == "combination") {
            return Err("A vehicle class is car, freight or service, or combination for a loading bay".into());
        }
        anchor["vehicle_class"] = json!(class);
    }
    if let Some(yaw) = fields.yaw {
        if kind == "driveway" {
            return Err("A Driveway faces into the lot from its street edge".into());
        }
        let yaw = f64::from(crate::assets::authoring::edits::rotation_degrees(yaw as f32)).to_radians();
        anchor["forward"] = snapped_forward(yaw.sin(), yaw.cos());
    }
    if let Some([x, z]) = at {
        let mut position = anchor["position"].as_array().cloned().unwrap_or_else(|| vec![json!(0.0); 3]);
        position.resize(3, json!(0.0));
        position[0] = json!(mm(x));
        position[2] = json!(mm(z));
        anchor["position"] = Value::Array(position);
    }
    if kind == "driveway" {
        place_driveway(&params, &mut anchor, [hx, hz]);
    }
    check_in_lot(&anchor, [hx, hz])?;
    list(asset.params_mut(), "anchors")[index] = anchor;
    Ok(format!("set access point #{index}"))
}

// A Driveway onto its street's lot edge, its centre half its width inside the edge's ends,
// facing in (`place_driveway`). Only coordinates the clamp changes are written.
fn place_driveway(params: &Value, anchor: &mut Value, half: [f64; 2]) {
    let f = &params["frontage_forward"];
    let street = [number(&f[0]) as f32, number(&f[2]) as f32];
    let width = anchor["width_m"].as_f64().unwrap_or(3.0).max(0.1) as f32;
    let position = [number(&anchor["position"][0]) as f32, number(&anchor["position"][2]) as f32];
    let placed = clamp_driveway_to_street_edge(
        [half[0] as f32, half[1] as f32],
        street,
        width * 0.5,
        position,
    );
    for (axis, slot) in [(0, 0), (1, 2)] {
        if (placed[axis] - position[axis]).abs() > 1e-5 {
            anchor["position"][slot] = json!(mm(f64::from(placed[axis])));
        }
    }
    let inward = [-street[0], -street[1]];
    let current = [number(&anchor["forward"][0]) as f32, number(&anchor["forward"][2]) as f32];
    if current != inward {
        anchor["forward"] = json!([f64::from(inward[0]) + 0.0, 0.0, f64::from(inward[1]) + 0.0]);
    }
}

// Site validation's rule for an access point: its point and painted footprint inside the lot.
fn check_in_lot(anchor: &Value, [hx, hz]: [f64; 2]) -> Result<(), String> {
    const EDGE: f64 = 0.001;
    let inside = |x: f64, z: f64| x.abs() <= hx + EDGE && z.abs() <= hz + EDGE;
    let name = anchor["name"].as_str().unwrap_or_default();
    let kind = anchor["anchor_type"].as_str().unwrap_or_default().replace('_', " ");
    let refuse = || Err(format!("{kind} '{name}' would leave the lot (±{hx} × ±{hz} m)"));
    if !inside(number(&anchor["position"][0]), number(&anchor["position"][2])) {
        return refuse();
    }
    let footprint = serde_json::from_value::<crate::assets::Anchor>(json!({
        "type": anchor["anchor_type"], "name": name, "position": anchor["position"],
        "forward": anchor["forward"], "width_m": anchor["width_m"], "length_m": anchor["length_m"],
    }))
    .ok()
    .and_then(|parsed| crate::assets::asset::validation::site_anchor_footprint(&parsed));
    if footprint
        .into_iter()
        .flatten()
        .any(|[x, z]| !inside(f64::from(x), f64::from(z)))
    {
        return refuse();
    }
    Ok(())
}

/// Move access point `name` to `[x, z]`, and `carry` others by the same offset: `bays` move
/// whole with their waypoints, `routes` only their waypoints (so a gate's dock keeps its way in
/// when the gate slides along the frontage; the offset is the anchor's own after its edge clamp).
pub(super) fn move_anchor(
    asset: &mut Asset,
    name: &str,
    at: [f64; 2],
    bays: &[String],
    routes: &[String],
) -> Op {
    let index = find(asset.params(), "anchors", name)?;
    let before = asset.params()["anchors"][index]["position"].clone();
    let backup = asset.params().clone();
    let mut said = set_anchor(asset, name, Some(at), &AnchorFields::default())?;
    let after = &asset.params()["anchors"][index]["position"];
    let (dx, dz) = (number(&after[0]) - number(&before[0]), number(&after[2]) - number(&before[2]));
    let result = (|| {
        let [hx, hz] = asset.lot_half();
        for (carried, whole) in bays.iter().map(|b| (b, true)).chain(routes.iter().map(|r| (r, false))) {
            let other = find(asset.params(), "anchors", carried)?;
            let mut anchor = asset.params()["anchors"][other].clone();
            if whole {
                anchor["position"][0] = json!(mm(number(&anchor["position"][0]) + dx));
                anchor["position"][2] = json!(mm(number(&anchor["position"][2]) + dz));
                check_in_lot(&anchor, [hx, hz])?;
            }
            for key in ["route_in", "route_out"] {
                let Some(points) = anchor[key].as_array().cloned() else { continue };
                let moved: Vec<[f64; 2]> = points
                    .iter()
                    .map(|p| [mm(number(&p[0]) + dx), mm(number(&p[1]) + dz)])
                    .collect();
                if let Some((k, _)) = moved
                    .iter()
                    .enumerate()
                    .find(|(_, p)| p[0].abs() > hx + 0.001 || p[1].abs() > hz + 0.001)
                {
                    return Err(format!("waypoint {} of '{carried}' would leave the lot", k + 1));
                }
                anchor[key] = json!(moved);
            }
            list(asset.params_mut(), "anchors")[other] = anchor;
        }
        Ok(())
    })();
    if let Err(error) = result {
        *asset.params_mut() = backup;
        return Err(error);
    }
    said.push_str(&format!(" (moved by {} m, {} m)", mm(dx), mm(dz)));
    Ok(said)
}

/// The mesh part panel's transform fields on part `name` (`part`): its position `[x, z]` and
/// yaw (the rotate gesture's `rotation_degrees`: wrapped to ±180°, snapped to a cardinal
/// within 4°, else to 0.1°), at the position fields' 0.1 mm. `carry` names access points that
/// turn and move with the part as if fixed to it (an entrance on the model's door), with their
/// waypoints; the footprint and passages are part-local and follow on their own. Refused,
/// naming it, when the part's box or a carried point would leave the lot (the editor's field
/// clamps it instead).
pub(super) fn set_part(
    asset: &mut Asset,
    name: &str,
    at: Option<[f64; 2]>,
    yaw: Option<f64>,
    carry: &[String],
) -> Op {
    let index = find(asset.params(), "mesh_parts", name)?;
    let backup = asset.params().clone();
    let part = &backup["mesh_parts"][index];
    let old = [number(&part["position"][0]), number(&part["position"][2])];
    let old_yaw = number(&part["rotation_degrees"][1]);
    let new = at.map_or(old, |[x, z]| [mm(x), mm(z)]);
    let new_yaw = yaw.map_or(old_yaw, |y| {
        f64::from(crate::assets::authoring::edits::rotation_degrees(y as f32)) + 0.0
    });
    let [hx, hz] = asset.lot_half();
    let mut moved = part.clone();
    moved["position"][0] = json!(new[0]);
    moved["position"][2] = json!(new[1]);
    let mut rotation = moved["rotation_degrees"].as_array().cloned().unwrap_or_else(|| vec![json!(0.0); 3]);
    rotation.resize(3, json!(0.0));
    rotation[1] = json!(new_yaw);
    moved["rotation_degrees"] = Value::Array(rotation);
    let bounds = asset.part_bounds.get(index * 6..index * 6 + 6);
    if let Some(b) = bounds.filter(|b| b[3] - b[0] >= 0.001 && b[5] - b[2] >= 0.001) {
        let mut placed = crate::assets::MeshPart::single_lod0("", "");
        placed.position = [new[0] as f32, number(&moved["position"][1]) as f32, new[1] as f32];
        placed.rotation_degrees = [0.0, new_yaw as f32, 0.0];
        placed.scale = moved["scale"].as_f64().unwrap_or(1.0) as f32;
        placed.pivot_offset = moved
            .get("pivot_offset")
            .and_then(Value::as_array)
            .map(|p| [0, 1, 2].map(|i| number(&p[i]) as f32));
        let plan = placed.plan_bounds([[b[0], b[1], b[2]], [b[3], b[4], b[5]]]);
        if !crate::assets::asset::geometry::fits_lot(plan, [hx as f32, hz as f32], 0.01) {
            return Err(format!(
                "mesh part '{}' would leave the lot (±{hx} × ±{hz} m): its box spans x {:.2}..{:.2}, z {:.2}..{:.2}",
                part["name"].as_str().unwrap_or_default(),
                plan[0][0], plan[1][0], plan[0][1], plan[1][1]
            ));
        }
    }
    list(asset.params_mut(), "mesh_parts")[index] = moved;
    // A carried point keeps its place on the part: turned by the yaw's change about the part's
    // position, then moved with it (`local_transform`: x' = x cos + z sin, z' = z cos - x sin).
    let turn = (new_yaw - old_yaw).to_radians();
    let (sin, cos) = turn.sin_cos();
    let carry_point = |[x, z]: [f64; 2]| {
        let (dx, dz) = (x - old[0], z - old[1]);
        [mm(new[0] + dx * cos + dz * sin), mm(new[1] + dz * cos - dx * sin)]
    };
    let result = (|| {
        for carried in carry {
            let other = find(asset.params(), "anchors", carried)?;
            let mut anchor = asset.params()["anchors"][other].clone();
            if anchor["anchor_type"] == "driveway" {
                return Err(format!("Driveway '{carried}' stays on its street edge: move it with move-anchor"));
            }
            let [x, z] = carry_point([number(&anchor["position"][0]), number(&anchor["position"][2])]);
            anchor["position"][0] = json!(x);
            anchor["position"][2] = json!(z);
            let [fx, fz] = [number(&anchor["forward"][0]), number(&anchor["forward"][2])];
            anchor["forward"] = snapped_forward(fx * cos + fz * sin, fz * cos - fx * sin);
            check_in_lot(&anchor, [hx, hz])?;
            for key in ["route_in", "route_out"] {
                let Some(points) = anchor[key].as_array().cloned() else { continue };
                let turned: Vec<[f64; 2]> =
                    points.iter().map(|p| carry_point([number(&p[0]), number(&p[1])])).collect();
                if let Some(k) = turned.iter().position(|p| p[0].abs() > hx + 0.001 || p[1].abs() > hz + 0.001) {
                    return Err(format!("waypoint {} of '{carried}' would leave the lot", k + 1));
                }
                anchor[key] = json!(turned);
            }
            list(asset.params_mut(), "anchors")[other] = anchor;
        }
        Ok(())
    })();
    if let Err(error) = result {
        *asset.params_mut() = backup;
        return Err(error);
    }
    Ok(format!("set mesh part #{index} at ({}, {}), yaw {new_yaw}°", new[0], new[1]))
}

/// The route panel's commands on loading bay or parking spot `name` (`route`): `add` (before
/// `waypoint`, or at the end), `move` and `delete` of a waypoint of `way` ("in" or "out"),
/// `exit` (a Driveway's name, empty clears it and the way out), `stand` (`tail_in`, or
/// `nose_in`/empty for the default), `unpin` (a spot's Back to automatic), `clear` (every
/// waypoint of the way, as deleting each), `arc` (`route_arc`) and `pin` (Edit this route,
/// `car_route_to_pin`) and `propose` (a proposed own route, `propose_car_route`).
pub(super) fn route(asset: &mut Asset, name: &str, op: &RouteOp) -> Op {
    let index = find(asset.params(), "anchors", name)?;
    let params = asset.params().clone();
    let mut anchor = params["anchors"][index].clone();
    if !matches!(anchor["anchor_type"].as_str(), Some("loading_bay" | "parking")) {
        return Err("This action is not available for the complete selection".into());
    }
    match op {
        RouteOp::Arc { way_in, after, radius, angle, left } => {
            if anchor["anchor_type"] == "parking" && !way_in {
                return Err("A parking spot's route has only a way in".into());
            }
            if !way_in && anchor.get("exit").is_none() {
                return Err("Name the exit Driveway before adding a way out".into());
            }
            let (at, arc) = crate::simulation::parking::validation::route_arc(
                &params, index, *way_in, *after, *radius as f32, *angle as f32, *left,
            )?;
            let key = if *way_in { "route_in" } else { "route_out" };
            let mut points = anchor[key].as_array().cloned().unwrap_or_default();
            for (k, [x, z]) in arc.into_iter().enumerate() {
                points.insert(at + k, json!([mm(f64::from(x)), mm(f64::from(z))]));
            }
            anchor[key] = Value::Array(points);
        }
        RouteOp::Pin => {
            let points = crate::simulation::parking::validation::car_route_to_pin(
                &params,
                &asset.part_bounds,
                index,
            )?;
            anchor["route_in"] = json!(points);
        }
        RouteOp::Propose => {
            let proposal = crate::simulation::parking::validation::propose_car_route(
                &params,
                &asset.part_bounds,
                index,
            )?;
            anchor["route_in"] = json!(proposal.waypoints);
            list(asset.params_mut(), "anchors")[index] = anchor;
            return Ok(proposal_text(name, &proposal));
        }
        RouteOp::Clear { way_in } => {
            let key = if *way_in { "route_in" } else { "route_out" };
            let count = anchor[key].as_array().map_or(0, Vec::len);
            for _ in 0..count {
                edit_route(&mut anchor, "delete", if *way_in { "in" } else { "out" }, Some(0), None, "")?;
            }
        }
        RouteOp::Edit { op, way_in, waypoint, point, value } => {
            edit_route(&mut anchor, op, if *way_in { "in" } else { "out" }, *waypoint, *point, value)?;
        }
    }
    list(asset.params_mut(), "anchors")[index] = anchor;
    Ok(format!("edited the route of access point #{index}"))
}

// The proposal (`TOOLS-53`) as the `route` lines that make it, for a batch file: `clear` first,
// so the lines also replace an own route that fails.
fn proposal_text(name: &str, proposal: &crate::simulation::parking::validation::RouteProposal) -> String {
    let quoted = if name.contains(char::is_whitespace) { format!("'{name}'") } else { name.to_owned() };
    let mut text = format!(
        "proposed a route for {quoted} from Driveway '{}': {} waypoint(s), {:.2} m, every bend under 30° ({} states searched); as route lines:\nroute {quoted} clear",
        proposal.driveway,
        proposal.waypoints.len(),
        proposal.length_m,
        proposal.expanded
    );
    for [x, z] in &proposal.waypoints {
        text.push_str(&format!("\nroute {quoted} add {x} {z}"));
    }
    text
}

/// One `route` command.
pub(super) enum RouteOp {
    /// `add`, `move`, `delete`, `exit`, `stand` or `unpin`.
    Edit {
        op: String,
        way_in: bool,
        waypoint: Option<usize>,
        point: Option<[f64; 2]>,
        value: String,
    },
    Arc {
        way_in: bool,
        after: Option<usize>,
        radius: f64,
        angle: f64,
        left: bool,
    },
    Pin,
    /// A proposed own route (`TOOLS-53`, `propose_car_route`).
    Propose,
    Clear {
        way_in: bool,
    },
}

// `commands.rs` `edit_route`, on the document's JSON.
fn edit_route(
    anchor: &mut Value,
    op: &str,
    way: &str,
    waypoint: Option<usize>,
    point: Option<[f64; 2]>,
    value: &str,
) -> Result<(), String> {
    let object = anchor.as_object_mut().ok_or("Invalid access point")?;
    if object.get("anchor_type").and_then(Value::as_str) == Some("parking") {
        match op {
            "unpin" if object.contains_key("route_in") => {
                object.remove("route_in");
                return Ok(());
            }
            "unpin" => return Err("This spot already follows the automatic route".into()),
            "add" | "move" | "delete" if way == "in" => {}
            _ => return Err("A parking spot's route has only a way in".into()),
        }
    } else if op == "unpin" {
        return Err("Unsupported route edit".into());
    }
    if op == "stand" {
        match value.trim() {
            "tail_in" => {
                object.insert("stand".into(), json!("tail_in"));
            }
            "nose_in" | "" => {
                object.remove("stand");
            }
            _ => return Err("Unsupported stand".into()),
        }
        return Ok(());
    }
    if op == "exit" {
        let exit = value.trim();
        if exit.is_empty() {
            object.remove("exit");
            object.remove("route_out");
        } else {
            object.insert("exit".into(), json!(exit));
        }
        return Ok(());
    }
    let key = match way {
        "in" => "route_in",
        "out" if object.contains_key("exit") => "route_out",
        "out" => return Err("Name the exit Driveway before adding a way out".into()),
        _ => return Err("Unsupported route".into()),
    };
    let mut points = object.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
    let point = || {
        point
            .filter(|p| p.iter().all(|v| v.is_finite()))
            .map(|p| json!(p))
            .ok_or("Expected two finite numbers")
    };
    let most = crate::assets::asset::validation::MAX_ROUTE_POINTS - 3;
    match op {
        "add" if points.len() >= most => {
            return Err(format!("A way holds at most {most} waypoints"));
        }
        "add" => {
            let at = waypoint.unwrap_or(points.len()).min(points.len());
            points.insert(at, point()?);
        }
        "move" | "delete" => {
            let index = waypoint
                .filter(|&i| i < points.len())
                .ok_or("The waypoint no longer exists")?;
            if op == "move" {
                points[index] = point()?;
            } else {
                points.remove(index);
            }
        }
        _ => return Err("Unsupported route edit".into()),
    }
    if points.is_empty() {
        object.remove(key);
    } else {
        object.insert(key.into(), Value::Array(points));
    }
    Ok(())
}

/// A marked setback strip (`BUILD-05`) `width` wide, centred across on access point `to`, from
/// the pad's front edge to the lot's front line: a new surface laid as a rectangle and marked.
pub(super) fn add_setback_strip(
    asset: &mut Asset,
    to: &str,
    width: f64,
    name: Option<&str>,
    material: &str,
) -> Op {
    if !(width.is_finite() && width >= 0.01) {
        return Err("A strip needs a width of at least 1 cm".into());
    }
    let index = find(asset.params(), "anchors", to)?;
    let manifest = super::check::exported_manifest(asset)
        .map_err(|e| format!("The document does not export yet ({e}): the strip needs its pad"))?;
    let pad = super::check::pad(&manifest);
    let f = &asset.params()["frontage_forward"];
    let (fx, fz) = (number(&f[0]), number(&f[2]));
    let norm = (fx * fx + fz * fz).sqrt();
    if norm < 1e-6 {
        return Err("The asset has no frontage direction".into());
    }
    let (fx, fz) = (fx / norm, fz / norm);
    // The setback frame: `s` across `(-f.z, f.x)`, `t` towards the street.
    let local = |x: f64, z: f64| [-x * fz + z * fx, x * fx + z * fz];
    let world = |s: f64, t: f64| [mm(-s * fz + t * fx), mm(s * fx + t * fz)];
    let p = &asset.params()["anchors"][index]["position"];
    let centre = local(number(&p[0]), number(&p[2]))[0];
    let [hx, hz] = asset.lot_half();
    let front = [[-hx, -hz], [hx, -hz], [hx, hz], [-hx, hz]]
        .iter()
        .map(|&[x, z]| local(x, z)[1])
        .fold(f64::NEG_INFINITY, f64::max);
    let (s0, s1) = (centre - width * 0.5, centre + width * 0.5);
    let hull: Vec<[f64; 2]> = pad.iter().map(|v| local(f64::from(v.x), f64::from(v.y))).collect();
    // The pad's front edge across the strip: its nearest point to the street there (so the strip
    // meets the pad's paving along its whole width).
    let mut start = f64::INFINITY;
    for s in [s0, s1].into_iter().chain(hull.iter().map(|p| p[0]).filter(|&s| s > s0 && s < s1)) {
        let mut edge: Option<f64> = None;
        for i in 0..hull.len() {
            let (a, b) = (hull[i], hull[(i + 1) % hull.len()]);
            if s < a[0].min(b[0]) || s > a[0].max(b[0]) {
                continue;
            }
            let t = if a[0] == b[0] { a[1].max(b[1]) } else { a[1] + (b[1] - a[1]) * ((s - a[0]) / (b[0] - a[0])) };
            edge = Some(edge.map_or(t, |e: f64| e.max(t)));
        }
        start = start.min(edge.ok_or("The strip lies beside the pad, not in front of it")?);
    }
    if start >= front - 0.01 {
        return Err("The pad reaches the front line there: no room for a setback strip".into());
    }
    let a = world(s0, start);
    let b = world(s1, front);
    let name = match name {
        Some(name) => name.to_owned(),
        None => unique_name(
            "setback",
            &mut names(asset.params()["site_surfaces"].as_array().map(Vec::as_slice).unwrap_or_default()),
        ),
    };
    let said = add_surface(asset, material, a, b, Some(&name), true)?;
    Ok(format!(
        "{said}: a setback strip {width} m wide from the pad's front edge ({:.4}) to the front line ({front}), corners {a:?} and {b:?}",
        start
    ))
}

/// One `passage` command on a mesh part (`PARK-19`).
pub(super) enum PassageOp {
    /// Add passage: at the part's front face, opening into it along part-local -Z.
    Add,
    /// Delete passage `passage`.
    Delete { passage: String },
    /// One of the panel's fields of `passage`: `name`, `x` or `z` (the mouth's part-local
    /// coordinate), `forward` (`+x`, `-x`, `+z` or `-z`, part-local), `width`, `length`,
    /// `height` (the clear height) or `through` (`on` or `off`).
    Set { passage: String, field: String, value: String },
}

// A part's passage by name or `#<index>`, as `find` does for the document's lists.
fn find_passage(passages: &[Value], name: &str) -> Result<usize, String> {
    find(&json!({ "passages": passages }), "passages", name)
        .map_err(|e| e.replace("mesh part", "passage"))
}

/// The Passages panel's edits through the document's `passage` command (`commands.rs`
/// `edit_passages`, on the document's JSON), with its refusals: Add puts one where the panel
/// does (its part's bounds' centre across and its +Z face, part-local, from the bounds read
/// from the model) with the command's defaults and a unique name; a field edit writes what the
/// panel's field sends. The lot-axis and bounds rules stay validation's, as in the editor.
pub(super) fn passage(asset: &mut Asset, part: &str, op: &PassageOp) -> Op {
    let index = find(asset.params(), "mesh_parts", part)?;
    let bounds = asset.part_bounds.get(index * 6..index * 6 + 6).map(<[f32]>::to_vec);
    let entry = &mut list(asset.params_mut(), "mesh_parts")[index];
    let mut passages = entry["passages"].as_array().cloned().unwrap_or_default();
    let said = match op {
        PassageOp::Add => {
            let b = bounds.ok_or("The part has no bounds read from its model")?;
            // Godot's `AABB.get_center()` in `f32`: position plus half the size.
            let centre = b[0] + (b[3] - b[0]) * 0.5;
            let name = unique_name("passage", &mut names(&passages));
            passages.push(json!({"name": name,
                "position": [f64::from(centre), 0.0, f64::from(b[5])], "forward": [0.0, 0.0, -1.0],
                "width_m": 5.0, "length_m": 8.0, "clear_height_m": 4.5, "through": false}));
            format!("added passage '{name}' to mesh part #{index}")
        }
        PassageOp::Delete { passage } => {
            let at = find_passage(&passages, passage)?;
            passages.remove(at);
            format!("removed passage #{at} of mesh part #{index}")
        }
        PassageOp::Set { passage, field, value } => {
            let at = find_passage(&passages, passage)?;
            set_passage_field(&mut passages, at, field, value)?;
            format!("set passage #{at} of mesh part #{index}: {field} {value}")
        }
    };
    entry["passages"] = json!(passages);
    Ok(said)
}

// One passage field, as `edit_passages` "set" takes what the panel's field sends.
fn set_passage_field(
    passages: &mut [Value],
    at: usize,
    field: &str,
    value: &str,
) -> Result<(), String> {
    let number = || {
        value
            .parse::<f64>()
            .map_err(|_| format!("{field} expects a number, not '{value}'"))
    };
    let unique =
        |name: &str| passages.iter().enumerate().all(|(i, p)| i == at || p["name"] != name);
    match field {
        "name" => {
            let name = value.trim();
            if name.is_empty() {
                return Err("Name cannot be empty".into());
            }
            if !unique(name) {
                return Err("That name is already in use".into());
            }
            passages[at]["name"] = json!(name);
        }
        // A mouth field writes its own coordinate and keeps the other's stored value.
        "x" | "z" => {
            let v = number()?;
            if !v.is_finite() {
                return Err("Expected three finite numbers".into());
            }
            let position = &passages[at]["position"];
            let mut stored: Vec<f64> =
                (0..3).map(|i| position[i].as_f64().unwrap_or(0.0)).collect();
            stored[if field == "x" { 0 } else { 2 }] = v;
            passages[at]["position"] = json!(stored);
        }
        "forward" => {
            passages[at]["forward"] = match value {
                "-z" | "-Z" => json!([0.0, 0.0, -1.0]),
                "+z" | "+Z" => json!([0.0, 0.0, 1.0]),
                "-x" | "-X" => json!([-1.0, 0.0, 0.0]),
                "+x" | "+X" => json!([1.0, 0.0, 0.0]),
                _ => return Err(format!("forward is +x, -x, +z or -z, not '{value}'")),
            };
        }
        "width" | "length" | "height" => {
            let size = number()?;
            if !size.is_finite() || size <= 0.0 {
                return Err("A passage's sizes must be greater than zero".into());
            }
            let key = match field {
                "width" => "width_m",
                "length" => "length_m",
                _ => "clear_height_m",
            };
            passages[at][key] = json!(size);
        }
        "through" => {
            passages[at]["through"] = json!(match value {
                "on" => true,
                "off" => false,
                _ => return Err(format!("through is on or off, not '{value}'")),
            });
        }
        _ => return Err("Unsupported passage field".into()),
    }
    Ok(())
}

/// Copy the asset folder to `<pack>/assets/<new_id>` with every file (models, textures,
/// thumbnail), its document's `asset_id` (and `display_name`) changed, written through the
/// export. `pack.toml` and `checksums.sha256` are left alone: assets load without them.
pub(super) fn copy_asset(asset: &Asset, new_id: &str, display_name: Option<&str>) -> Result<Asset, String> {
    let assets = asset.dir.parent().ok_or("The asset folder has no pack")?;
    if !crate::assets::authoring::files::safe_relative(new_id) || new_id.contains('/') {
        return Err(format!("Invalid asset id '{new_id}'"));
    }
    let target = assets.join(new_id);
    if target.exists() {
        return Err(format!("{} already exists", target.display()));
    }
    // Validate the new id and name through the export before touching the disk.
    let mut probe = Asset { dir: target.clone(), ..asset.clone_document() };
    probe.params_mut()["asset_id"] = json!(new_id);
    if let Some(name) = display_name {
        probe.params_mut()["display_name"] = json!(name);
    }
    probe.export_text()?;
    copy_folder(&asset.dir, &target)?;
    let mut copy = Asset::open(&target)?;
    copy.params_mut()["asset_id"] = json!(new_id);
    if let Some(name) = display_name {
        copy.params_mut()["display_name"] = json!(name);
    }
    if let Err(error) = copy.write() {
        let _ = std::fs::remove_dir_all(&target);
        return Err(error);
    }
    Asset::open(&target)
}

fn copy_folder(from: &std::path::Path, to: &std::path::Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    for entry in std::fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        let path = entry.path();
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            copy_folder(&path, &target)?;
        } else if kind.is_file() {
            std::fs::copy(&path, &target).map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }
    Ok(())
}

impl Asset {
    // A copy of the document and bounds, for a dry run.
    pub(super) fn clone_document(&self) -> Asset {
        Asset {
            dir: self.dir.clone(),
            state: self.state.clone(),
            part_bounds: self.part_bounds.clone(),
            bounds_errors: self.bounds_errors.clone(),
            text: self.text.clone(),
        }
    }
}

/// `doors-from-facts`: the doors of the model's facts the asset does not state, by the draft's
/// rule (`parcel_page::doors_from_facts`: the main entrance, the dwellings' entrances, the
/// service doors and a workplace's loading doors), each turned by the transform of the part
/// showing the model, appended to the anchors after those it states (`PARCEL-13` round P13m).
/// The facts: `source` a sidecar or ledger entry file, or a folder holding
/// `<model>.model.json` (the model named by a part's LOD0 file, `<model>_lod0.glb`; the model
/// repository's `buildings/*/*/export/`, searched four folders deep), else the pack's ledger.
/// O(doors × anchors + the folder's walk).
pub(super) fn doors_from_facts(asset: &mut Asset, source: Option<&str>) -> Op {
    let file = match source {
        Some(path) if std::path::Path::new(path).is_dir() => Some(model_facts_file(asset, path)?),
        Some(path) => Some(std::path::PathBuf::from(path)),
        None => None,
    };
    let facts = super::footprint::read_facts(asset, file.as_deref().map(|f| f.to_str().unwrap_or_default()))?;
    let doors = crate::assets::authoring::parcel_page::doors_from_facts(asset.params(), &facts);
    if doors.is_empty() {
        return Ok("it states every door of the model's facts".into());
    }
    let names: Vec<String> = (doors.iter())
        .map(|d| format!("{} '{}'", d["anchor_type"].as_str().unwrap_or_default(), d["name"].as_str().unwrap_or_default()))
        .collect();
    list(asset.params_mut(), "anchors").extend(doors);
    Ok(format!("added {} door(s) from the model's facts: {}", names.len(), names.join(", ")))
}

// The `<model>.model.json` under `folder` for a part's LOD0 file `<model>_lod0.glb`, the first
// part's that has one; searched breadth first, four folders deep, names in sorted order.
fn model_facts_file(asset: &Asset, folder: &str) -> Result<std::path::PathBuf, String> {
    let models: Vec<String> = (asset.params()["mesh_parts"].as_array().into_iter().flatten())
        .filter_map(|part| part["lods"][0]["file"].as_str())
        .filter_map(|file| file.strip_suffix("_lod0.glb").map(|m| format!("{m}.model.json")))
        .collect();
    let mut level = vec![std::path::PathBuf::from(folder)];
    for _ in 0..=4 {
        let mut next = Vec::new();
        for dir in &level {
            let mut entries: Vec<_> = std::fs::read_dir(dir)
                .map_err(|e| format!("{}: {e}", dir.display()))?
                .filter_map(Result::ok)
                .map(|e| e.path())
                .collect();
            entries.sort();
            for path in entries {
                let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                if path.is_dir() {
                    next.push(path);
                } else if models.contains(&name) {
                    return Ok(path);
                }
            }
        }
        level = next;
    }
    Err(format!("no {} under {folder}", models.first().map_or("<model>.model.json", String::as_str)))
}
