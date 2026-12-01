// SPDX-License-Identifier: GPL-3.0-or-later

//! The walk plan of an editor document (`PARK-40` round W1): its inputs read from the lot
//! check's params (the editor's `_lot_check_params`, the command-line tool's `document_lot`),
//! the derived ways as JSON and the check's warnings. The asset editor's Foot ways overlay and
//! `metrum-asset check`/`plan` all call [`document_payload`], so they cannot disagree.
//! O(the derivation), once per call.

use super::{
    EntryKind, EntryPoint, NoWay, WalkArea, WalkInputs, WalkPlan, WalkStop, WalkStreet, WalkWall,
    Way, derive,
};
use crate::assets::asset::Passage;
use crate::assets::{AnchorStreet, CornerSide};
use serde_json::{Value, json};

/// The walker's clear height: every passage opens its part for walkers.
pub(super) const WALKER_CLEAR_HEIGHT_M: f32 = 0.0;

// A parking place's length when the anchor gives none, as the lot check reads it.
pub(super) const DEFAULT_PLACE_LENGTH_M: f64 = 5.0;

fn number(value: &Value, fallback: f64) -> f64 {
    value.as_f64().unwrap_or(fallback)
}

fn plan_xz(value: &Value) -> [f64; 2] {
    [number(&value[0], 0.0), number(&value[2], 0.0)]
}

pub(super) fn unit(v: [f64; 2]) -> Option<[f64; 2]> {
    let length = v[0].hypot(v[1]);
    (length > 1e-6).then(|| [v[0] / length, v[1] / length])
}

/// The walk plan's inputs of lot check params `params` (anchors, `site_surfaces`, `mesh_parts`,
/// `frontage_forward`, `lot_half_extents` or the lot's cells, `corner_side`) with the parts'
/// imported bounds, six floats each. O(document).
pub(crate) fn document_inputs(params: &Value, part_bounds: &[f32]) -> WalkInputs {
    let mut inputs = WalkInputs::default();
    // Paving only: a planting bed is not walked.
    for surface in params["site_surfaces"].as_array().into_iter().flatten() {
        if surface["material"] != "asphalt" && surface["material"] != "concrete" {
            continue;
        }
        let points: Vec<[f64; 2]> = surface["vertices"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|p| [number(&p[0], 0.0), number(&p[1], 0.0)])
            .collect();
        inputs.areas.push(WalkArea { points, level: 0 });
    }
    // Each part's walls less its passages, as the registry derives them for a class of no
    // height, and its plan box (`BUILD-06`).
    let mut parts = Vec::new();
    for (index, part) in params["mesh_parts"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        let mut placed = crate::assets::authoring::export_issues::placed_part(part);
        placed.imported_bounds = part_bounds
            .get(index * 6..index * 6 + 6)
            .filter(|b| b[3] - b[0] >= 0.001 && b[5] - b[2] >= 0.001)
            .map(|b| [[b[0], b[1], b[2]], [b[3], b[4], b[5]]]);
        placed.passages = part
            .get("passages")
            .and_then(|p| serde_json::from_value::<Vec<Passage>>(p.clone()).ok())
            .unwrap_or_default();
        parts.push(placed);
    }
    (inputs.walls, inputs.bounds) = part_walls(&parts);
    inputs.streets = streets(params);
    let anchors = params["anchors"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    // The main entrance: one anchor of type entrance named `main` (none when two are).
    let mains: Vec<usize> = (0..anchors.len())
        .filter(|&i| {
            anchors[i]["anchor_type"] == "entrance"
                && anchors[i]["name"].as_str().map(str::trim) == Some("main")
        })
        .collect();
    if let [index] = mains[..] {
        let anchor = &anchors[index];
        let front = inputs.streets.first().map_or([0.0, 1.0], |s| s.outward);
        let street = if anchor["street"] == "side" && inputs.streets.len() > 1 {
            AnchorStreet::Side
        } else {
            AnchorStreet::Front
        };
        inputs.entry_points.push(EntryPoint {
            anchor: index,
            name: "main".into(),
            owner: 0,
            tenant: None,
            pos: plan_xz(&anchor["position"]),
            forward: unit(plan_xz(&anchor["forward"])).unwrap_or(front),
            level: 0,
            kind: EntryKind::Door,
            street,
        });
    }
    for (index, anchor) in anchors.iter().enumerate() {
        if anchor["anchor_type"] != "parking" {
            continue;
        }
        let forward = unit(plan_xz(&anchor["forward"])).unwrap_or([0.0, 1.0]);
        let half = number(&anchor["length_m"], DEFAULT_PLACE_LENGTH_M) * 0.5;
        let [x, z] = plan_xz(&anchor["position"]);
        inputs.stops.push(WalkStop {
            anchor: index,
            pos: [x + forward[0] * half, z + forward[1] * half],
            level: 0,
        });
    }
    inputs
}

// The front street's lot line and, for a corner asset, the side street's (`ZONE-15`).
fn streets(params: &Value) -> Vec<WalkStreet> {
    let half = params.get("lot_half_extents").map_or_else(
        || ["lot_width_cells", "lot_depth_cells"].map(|key| number(&params[key], 1.0) * 5.0),
        |h| [number(&h[0], 0.0), number(&h[1], 0.0)],
    );
    let Some(front) = unit(plan_xz(&params["frontage_forward"])) else {
        return Vec::new();
    };
    let corner = params["corner_side"]
        .as_str()
        .and_then(CornerSide::from_name);
    lot_streets(half, front, corner)
}

/// The lot lines of a lot of half extents `half` facing unit `front`: the front street's and,
/// for a corner asset (`corner`), the side street's (`ZONE-15`). O(1).
pub(super) fn lot_streets(
    half: [f64; 2],
    front: [f64; 2],
    corner: Option<CornerSide>,
) -> Vec<WalkStreet> {
    let line = |street, n: [f64; 2]| WalkStreet {
        street,
        outward: n,
        edge: n[0].abs() * half[0] + n[1].abs() * half[1],
        half_along: n[1].abs() * half[0] + n[0].abs() * half[1],
    };
    let mut out = vec![line(AnchorStreet::Front, front)];
    if let Some(hand) = corner {
        let [x, z] = hand.side_axis([front[0] as f32, front[1] as f32]);
        out.push(line(AnchorStreet::Side, [f64::from(x), f64::from(z)]));
    }
    out
}

/// The walls of `parts` for a walker (each part's footprint or plan box less all its passages,
/// `BUILD-06`) and the parts' plan boxes, uncut, asset-local. O(the parts' walls).
pub(super) fn part_walls(parts: &[crate::assets::MeshPart]) -> (Vec<WalkWall>, Vec<WalkWall>) {
    let mut pool = crate::assets::asset::walls::WallPool::default();
    for part in parts {
        crate::assets::asset::walls::part_walls(part, WALKER_CLEAR_HEIGHT_M, &mut pool);
    }
    let walls = pool
        .polygons(0..pool.len())
        .map(|wall| WalkWall {
            points: wall.iter().map(|p| p.map(f64::from)).collect(),
            level: 0,
        })
        .collect();
    let bounds = parts
        .iter()
        .filter_map(crate::assets::asset::structure_footprint)
        .map(|[a, b]| WalkWall {
            points: [[a[0], a[1]], [b[0], a[1]], [b[0], b[1]], [a[0], b[1]]]
                .map(|p| p.map(f64::from))
                .to_vec(),
            level: 0,
        })
        .collect();
    (walls, bounds)
}

fn way_json(way: &Way) -> Value {
    json!({"points": way.points, "length_m": way.length_m, "straight": way.straight})
}

fn issue_name(issue: NoWay) -> &'static str {
    match issue {
        NoWay::NoPavingAtDoor => "no_paving_at_door",
        NoWay::ShortOfStreet => "short_of_street",
        NoWay::TooManyPoints(_) => "too_many_points",
    }
}

/// The walk plan of lot check params `params` with the parts' imported bounds as JSON:
/// `{entry_points [{anchor, label, name, owner, tenant, kind, street, door, station, straight_m, way
/// ({points, length_m, straight} or null), issue}], stops [{anchor, label, position, street ({street,
/// points, length_m} or null), owners [{owner, entry, points, length_m}]}], portals [{street,
/// from, to}], warnings [{anchor, level, message}]}`, asset-local `[x, z]`. O(the derivation).
pub(crate) fn document_payload(params: &Value, part_bounds: &[f32]) -> Value {
    let inputs = document_inputs(params, part_bounds);
    let plan = derive(&inputs);
    let anchors = params["anchors"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    payload(&inputs, &plan, anchors)
}

fn payload(inputs: &WalkInputs, plan: &WalkPlan, anchors: &[Value]) -> Value {
    let labels = crate::assets::authoring::export_issues::access_point_labels(anchors);
    let label = |anchor: usize| labels.get(anchor).cloned().unwrap_or_default();
    let entry_points: Vec<Value> = inputs
        .entry_points
        .iter()
        .zip(&plan.entries)
        .map(|(entry, way)| {
            json!({"anchor": entry.anchor, "label": label(entry.anchor), "name": entry.name, "owner": entry.owner,
                "tenant": entry.tenant, "kind": "door", "street": entry.street.name(),
                "door": [entry.pos[0] as f32, entry.pos[1] as f32], "station": way.station,
                "straight_m": way.straight_m,
                "way": way.way.as_ref().ok().map(way_json),
                "issue": way.way.as_ref().err().map(|&issue| issue_name(issue))})
        })
        .collect();
    let stops: Vec<Value> = inputs
        .stops
        .iter()
        .zip(&plan.stops)
        .map(|(stop, ways)| {
            let street = ways.street.as_ref().map(|(street, way)| {
                json!({"street": street.name(), "points": way.points, "length_m": way.length_m})
            });
            let owners: Vec<Value> = ways
                .owners
                .iter()
                .map(|o| json!({"owner": o.owner, "entry": o.entry, "points": o.way.points,
                    "length_m": o.way.length_m}))
                .collect();
            json!({"anchor": stop.anchor, "label": label(stop.anchor), "position": [stop.pos[0] as f32, stop.pos[1] as f32],
                "street": street, "owners": owners})
        })
        .collect();
    let portals: Vec<Value> = plan
        .portals
        .iter()
        .map(|p| json!({"street": p.street.name(), "from": p.ends[0], "to": p.ends[1]}))
        .collect();
    json!({"entry_points": entry_points, "stops": stops, "portals": portals,
        "warnings": warnings(inputs, plan, &labels)})
}

// The check's warnings (§5 of the analysis): an entry point without a way, and a note where its
// way is more than twice the straight line, which usually means a missing walk. Never blocking.
fn warnings(inputs: &WalkInputs, plan: &WalkPlan, labels: &[String]) -> Vec<Value> {
    let mut out = Vec::new();
    for (entry, way) in inputs.entry_points.iter().zip(&plan.entries) {
        let name = labels
            .get(entry.anchor)
            .cloned()
            .unwrap_or_else(|| format!("Entry point '{}'", entry.name));
        let line = match entry.street {
            AnchorStreet::Front => "the front line",
            AnchorStreet::Side => "the side street's line",
        };
        match &way.way {
            Err(issue) => {
                let why = match issue {
                    // Past the walls where they are the boxes; past the boxes where a footprint or
                    // a passage leaves the walls inside them (`BUILD-06`, D2).
                    NoWay::NoPavingAtDoor if inputs.bounds == inputs.walls => format!(
                        "no paving begins within {} m in front of the door, past the walls",
                        super::DOOR_LINK_REACH_M
                    ),
                    NoWay::NoPavingAtDoor => format!(
                        "no paving begins in front of the door within {} m past the walls or the building's bounds",
                        super::DOOR_LINK_REACH_M
                    ),
                    NoWay::ShortOfStreet => format!("its paving does not reach {line}"),
                    NoWay::TooManyPoints(n) => format!(
                        "its way has {n} points, more than {}",
                        super::MAX_WAY_POINTS
                    ),
                };
                out.push(json!({"anchor": entry.anchor, "level": "warning", "message": format!(
                    "{name} has no paved way to the street: {why}. Its walkers keep the straight line ({:.1} m).",
                    way.straight_m
                )}));
            }
            Ok(found) if f64::from(found.length_m) > 2.0 * f64::from(way.straight_m) => {
                out.push(json!({"anchor": entry.anchor, "level": "note", "message": format!(
                    "{name}'s paved way to the street is {:.1} m, more than twice the straight line ({:.1} m): a walk may be missing.",
                    found.length_m, way.straight_m
                )}));
            }
            Ok(_) => {}
        }
    }
    out
}

/// The walk plan's warnings in `payload` as Validate & export lists warnings: `{section, field,
/// anchor, message}`, the message led by "Warning:" or "Note:". O(warnings).
pub(crate) fn foot_way_warnings(payload: &Value) -> Vec<Value> {
    payload["warnings"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|w| {
            let word = if w["level"] == "note" {
                "Note"
            } else {
                "Warning"
            };
            json!({"section": "site", "field": "anchors", "anchor": w["anchor"],
                "message": format!("{word}: {}", w["message"].as_str().unwrap_or_default())})
        })
        .collect()
}
