// SPDX-License-Identifier: GPL-3.0-or-later

//! The asset editor's lot check: the placed game's car and dock proofs over the asset alone,
//! on an assumed straight street flush with the lot (`PARK-18`, `PARK-19`).
//!
//! The placed check's support is the asset's paving, as the site derivation extends it, and the
//! frontage road's surface. On a straight street the derivation extends nothing (the front gap
//! is under its 1 cm floor) and the road surface starts at the lot's street edge, so the editor
//! takes the paving as authored and an open street beyond that edge. Every Driveway's road
//! connection lies where the placed one does: on the street edge straight out from the anchor,
//! `BUILDING_SITE_ROAD_SAMPLE_INSET_M` into the street. A curved street's verge and a real
//! road's width are left to the placed building's inspector.
//!
//! A corner asset (`corner_side`, `ZONE-15`) also has a side street beyond its side edge. The
//! junction square beyond both edges is no support, and a Driveway's kerb cut keeps
//! `JUNCTION_STRETCH_M` clear of the lot's street corner, where a right-angle crossing of the
//! narrowest roads has its mouth: the placed proof's rule (`kerb_cut_clear_of_junctions`) where
//! the editor has no real road.

use super::super::geometry::{overlaps, precise, rectangle};
use super::drive_lines::car_envelopes;
use super::route::{arc_waypoints, drive_envelopes, starts_at};
use super::{
    AnchorBay, DockWayInput, DriveLines, KERB_CUT_IN_JUNCTION, ProofClass, Rejection,
    STREET_APPROACH_M, dock_ways,
    driveway_points_inward, is_dock_class, is_freight_class, opens_onto_street, validate_bay,
    validate_car_route, validate_dock,
};
use crate::assets::asset::passage::{check_passages_in_bounds, lot_axis_forward, passage_rectangle};
use crate::assets::asset::walls::{
    WallPool, asset_walls, check_footprint_in_bounds, check_footprint_shape, passage_cuts_no_wall, part_walls,
};
use crate::assets::asset::{MeshPart, Passage};
use crate::simulation::buildings::allocator::{
    BUILDING_SITE_ROAD_SAMPLE_INSET_M, CROSSING_CLEARANCE_SLACK_M, CROSSING_JUNCTION_CLEARANCE_M,
};
use crate::simulation::parking::paint::{PaintPlace, paint_rows, paint_segments};
use godot::prelude::Vector2;
use serde_json::{Map, Value, json};

mod propose;
pub(crate) use propose::{RouteProposal, propose_car_route};

// How far the assumed street reaches beyond the lot's street edge, and past its side edges. A
// corridor runs half a body length past its road connection (2.25 m for a car, 4 m for a
// truck); a real road with its sidewalk is wider than either.
const EDITOR_STREET_DEPTH_M: f32 = 8.0;

// A Driveway's width when the anchor gives none, as the placed proof reads it.
const DEFAULT_DRIVEWAY_WIDTH_M: f64 = 3.0;

// How far from a corner lot's street corner, along either street edge, a right-angle crossing's
// mouth lies (`ZONE-15`): the sidewalk's corner rounding, then the crosswalk. Vehicle lanes
// start at the mouth, so no kerb cut lies nearer the corner. With the largest rounding (the
// 1.5 m sidewalk's) this is the longest stretch of any equal-width corner (3.5 m from a 3 m
// sidewalk on, `ROAD-135`), so the warning stays on the safe side; placement tests the real
// mouths (`ZONE-23`).
const JUNCTION_STRETCH_M: f32 = (crate::simulation::network::roadbed::SIDEWALK_CORNER_RADIUS_M
    + crate::simulation::network::roadbed::CROSSWALK_DEPTH_M) as f32;

// The spacing of the preview's hatch lines over a corner asset's sidewalk rounding and junction
// stretches (`ZONE-15`).
const CORNER_HATCH_STEP_M: f32 = 0.4;

// How far off its lot edge a Driveway may lie and still count as on it, as asset validation
// reads it.
const EDGE_EPS_M: f32 = crate::assets::asset::validation::ANCHOR_FRONTAGE_EDGE_EPS_M;

// The asset as the editor sends it: anchors, paving and mesh parts in asset-local metres.
struct EditorLot<'a> {
    anchors: &'a [Value],
    support: Vec<Vec<[f64; 2]>>,
    // Lot axis pointing at the street and the lot's half width (x) and half depth (z).
    street: Option<(Vector2, Vector2)>,
    // A corner asset's lot axis pointing at its side street (`ZONE-15`).
    side: Option<Vector2>,
    // The assumed streets' rectangles beyond the lot's street edges.
    streets: Vec<[Vector2; 4]>,
    // The mesh parts with their passages and the bounds the editor imported, if any.
    parts: Vec<MeshPart>,
    // The walls each class meets, by `ProofClass` index (`BUILD-06`): the parts' footprints or
    // boxes less the passages high enough for it.
    walls: [Vec<Vec<Vector2>>; 2],
    // Parts whose passages did not parse: (part index, error).
    passage_errors: Vec<(usize, String)>,
    // Parts whose footprint did not parse: (part index, error).
    footprint_errors: Vec<(usize, String)>,
    // Whether the asset pins its cars to the straight path (`car_routes = "direct"`, `PARK-24`).
    direct: bool,
}

fn vector(value: &Value) -> Vector2 {
    Vector2::new(
        value[0].as_f64().unwrap_or(0.0) as f32,
        value[2].as_f64().unwrap_or(0.0) as f32,
    )
}

fn number(anchor: &Value, key: &str, fallback: f64) -> f32 {
    anchor[key].as_f64().unwrap_or(fallback) as f32
}

fn triple(value: &Value, fallback: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| value[i].as_f64().map_or(fallback[i], |v| v as f32))
}

fn point(p: Vector2) -> [f32; 2] {
    [p.x, p.y]
}

// The distance from the lot centre to its edge facing `outward`, a lot axis. O(1).
fn edge_distance(outward: Vector2, half: Vector2) -> f32 {
    outward.x.abs() * half.x + outward.y.abs() * half.y
}

// An anchor's waypoints under `key` (`route_in` or `route_out`) as `[x, z]` in asset-local
// metres. O(waypoints).
fn waypoints(anchor: &Value, key: &str) -> Vec<Vector2> {
    anchor[key]
        .as_array()
        .into_iter()
        .flatten()
        .map(|p| {
            Vector2::new(
                p[0].as_f64().unwrap_or(0.0) as f32,
                p[1].as_f64().unwrap_or(0.0) as f32,
            )
        })
        .collect()
}

// A car spot the lot check proves (`PARK-24`, `PARK-26`): its whole route from the road
// connection to the stop, how it was found and its Driveway's index among the usable ones (none
// for a street spot).
struct CarSpot {
    route: Vec<Vector2>,
    kind: &'static str,
    gate: Option<usize>,
}

/// The document's mesh parts as the manifest's, each with its imported bounds from
/// `part_bounds` (six floats per part, in part order; none where the box has no plan area), and
/// the parts whose passages or footprint could not be read, with why (they get none). Shared by
/// the lot check and the yard preview (`BUILD-06` F3), so both read the walls the registry
/// derives. O(parts × footprint points).
#[allow(clippy::type_complexity)]
pub(crate) fn document_mesh_parts(
    params: &Value,
    part_bounds: &[f32],
) -> (Vec<MeshPart>, Vec<(usize, String)>, Vec<(usize, String)>) {
    let mut passage_errors = Vec::new();
    let mut footprint_errors = Vec::new();
    let parts: Vec<_> = params["mesh_parts"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(index, part)| {
            let passages = match part.get("passages") {
                None | Some(Value::Null) => Vec::new(),
                Some(list) => serde_json::from_value::<Vec<Passage>>(list.clone())
                    .unwrap_or_else(|error| {
                        passage_errors.push((index, error.to_string()));
                        Vec::new()
                    }),
            };
            let bounds = part_bounds.get(index * 6..index * 6 + 6).and_then(|b| {
                (b[3] - b[0] >= 0.001 && b[5] - b[2] >= 0.001)
                    .then(|| [[b[0], b[1], b[2]], [b[3], b[4], b[5]]])
            });
            MeshPart {
                imported_bounds: bounds,
                name: part["name"].as_str().unwrap_or_default().to_owned(),
                position: triple(&part["position"], [0.0; 3]),
                rotation_degrees: triple(&part["rotation_degrees"], [0.0; 3]),
                scale: part["scale"].as_f64().unwrap_or(1.0) as f32,
                pivot_offset: part
                    .get("pivot_offset")
                    .filter(|v| v.is_array())
                    .map(|v| triple(v, [0.0; 3])),
                lods: Vec::new(),
                passages,
                footprint: crate::assets::authoring::export_issues::part_footprint(part)
                    .unwrap_or_else(|error| {
                        footprint_errors.push((index, error));
                        Vec::new()
                    }),
            }
        })
        .collect();
    (parts, passage_errors, footprint_errors)
}

impl<'a> EditorLot<'a> {
    // `part_bounds` holds six floats per mesh part, in part order: its imported mesh-root
    // bounds' minimum and maximum; a part without bounds has a box of no plan area. O(anchors +
    // support vertices + parts × P²).
    fn parse(params: &'a Value, part_bounds: &[f32]) -> Self {
        let anchors = params["anchors"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let mut support: Vec<Vec<[f64; 2]>> = params["site_surfaces"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|s| s["material"] == "asphalt" || s["material"] == "concrete")
            .filter_map(|s| s["vertices"].as_array())
            .map(|vertices| {
                vertices
                    .iter()
                    .map(|p| [p[0].as_f64().unwrap_or(0.0), p[1].as_f64().unwrap_or(0.0)])
                    .collect()
            })
            .collect();
        let half_extents = params.get("lot_half_extents").map(|h| {
            Vector2::new(
                h[0].as_f64().unwrap_or(0.0) as f32,
                h[1].as_f64().unwrap_or(0.0) as f32,
            )
        });
        let street = params
            .get("frontage_forward")
            .map(|outward| vector(outward).normalized())
            .zip(half_extents);
        // The side street's outward axis: the frontage turned a quarter right, `[f.z, -f.x]`,
        // as `AssetManifest::street_edge` turns it.
        let side = street.and_then(|(outward, _)| {
            let hand = crate::assets::CornerSide::from_name(params["corner_side"].as_str()?)?;
            let [x, z] = hand.side_axis([outward.x, outward.y]);
            Some(Vector2::new(x, z))
        });
        let mut streets = Vec::new();
        if let Some((outward, half)) = street {
            // The open street: from the lot's street edge outward, and past both side edges; a
            // corner asset's two streets stop at each other's edge line, so the junction square
            // beyond both is no support.
            let mut open = |outward: Vector2, corner: Option<Vector2>| {
                let edge = edge_distance(outward, half);
                let along = outward.y.abs() * half.x + outward.x.abs() * half.y;
                let (width, shift) = match corner {
                    None => (2.0 * (along + EDITOR_STREET_DEPTH_M), Vector2::ZERO),
                    Some(corner) => (
                        2.0 * along + EDITOR_STREET_DEPTH_M,
                        -corner * (EDITOR_STREET_DEPTH_M * 0.5),
                    ),
                };
                let road = rectangle(
                    outward * (edge + EDITOR_STREET_DEPTH_M * 0.5) + shift,
                    outward,
                    width,
                    EDITOR_STREET_DEPTH_M,
                );
                support.push(precise(&road));
                streets.push(road);
            };
            open(outward, side);
            if let Some(side) = side {
                open(side, Some(outward));
            }
        }
        let (parts, passage_errors, footprint_errors) = document_mesh_parts(params, part_bounds);
        // Each class meets the parts' footprints or boxes less the passages high enough for it,
        // as the registry derives them for a placed site (`BUILD-06`).
        let walls = ProofClass::ALL.map(|class| {
            let mut local = WallPool::default();
            for part in &parts {
                part_walls(part, class.proof().clear_height, &mut local);
            }
            local
                .polygons(0..local.len())
                .map(|wall| wall.iter().map(|&[x, z]| Vector2::new(x, z)).collect())
                .collect()
        });
        Self {
            anchors,
            support,
            street,
            side,
            streets,
            parts,
            walls,
            passage_errors,
            footprint_errors,
            direct: params["car_routes"] == "direct",
        }
    }

    // The anchors of `kind` passing `admits`, as (anchor index, centred bay), entry edge to
    // centre as `lot_proof` reads them.
    fn bays(&self, kind: &str, admits: impl Fn(&Value) -> bool) -> Vec<(usize, AnchorBay)> {
        self.anchors
            .iter()
            .enumerate()
            .filter(|(_, a)| a["anchor_type"] == kind && admits(a))
            .map(|(index, a)| {
                let forward = vector(&a["forward"]).normalized();
                let length = number(a, "length_m", 5.0);
                let bay = AnchorBay {
                    pos: vector(&a["position"]) + forward * (length * 0.5),
                    forward,
                    width: number(a, "width_m", 2.5),
                    length,
                };
                (index, bay)
            })
            .collect()
    }

    // The outward axis of the street a Driveway at `position` serves: the side street's when it
    // lies on a corner asset's side edge (`ZONE-15`), else the front street's. O(1).
    fn driveway_street(&self, position: Vector2) -> Option<Vector2> {
        let (outward, half) = self.street?;
        Some(
            self.side
                .filter(|&side| {
                    (position.dot(outward) - edge_distance(outward, half)).abs() > EDGE_EPS_M
                        && (position.dot(side) - edge_distance(side, half)).abs() <= EDGE_EPS_M
                })
                .unwrap_or(outward),
        )
    }

    // Whether a corner asset's Driveway `a` cuts its kerb within `JUNCTION_STRETCH_M` of the lot's
    // street corner (`ZONE-15`). An ordinary asset assumes no junction. O(1).
    fn in_junction_stretch(&self, a: &Value) -> bool {
        let (Some((outward, half)), Some(side)) = (self.street, self.side) else {
            return false;
        };
        let position = vector(&a["position"]);
        let Some(serves) = self.driveway_street(position) else {
            return false;
        };
        // The other street's axis: the corner lies on that edge line.
        let other = if serves == outward { side } else { outward };
        let from_corner = edge_distance(other, half) - position.dot(other);
        from_corner - number(a, "width_m", DEFAULT_DRIVEWAY_WIDTH_M) * 0.5 < JUNCTION_STRETCH_M
    }

    // The name, road connection and approach, and unit inward heading of every Driveway passing
    // `admits` that is at least the class's gate width, points into the lot from the edge of the
    // street it serves and keeps its kerb cut out of the junction. Without a street the approach
    // stands for the connection, as before `PARK-18`.
    fn driveway_paths(
        &self,
        class: ProofClass,
        admits: impl Fn(&Value) -> bool,
    ) -> Vec<(&'a str, [Vector2; 2], Vector2)> {
        let row = class.proof();
        self.anchors
            .iter()
            .filter(|a| a["anchor_type"] == "driveway" && admits(a))
            .filter(|a| number(a, "width_m", DEFAULT_DRIVEWAY_WIDTH_M) >= row.min_gate)
            .filter(|a| {
                self.driveway_street(vector(&a["position"])).is_none_or(|outward| {
                    driveway_points_inward(vector(&a["forward"]).normalized(), outward)
                })
            })
            .filter(|a| !self.in_junction_stretch(a))
            .map(|a| {
                let position = vector(&a["position"]);
                let inward = vector(&a["forward"]).normalized();
                let approach = position + inward * row.lead;
                let connection = self.street.zip(self.driveway_street(position)).map_or(
                    approach,
                    |((_, half), outward)| {
                        position
                            + outward
                                * (edge_distance(outward, half) - position.dot(outward)
                                    + BUILDING_SITE_ROAD_SAMPLE_INSET_M)
                    },
                );
                let name = a["name"].as_str().unwrap_or_default().trim();
                (name, [connection, approach], inward)
            })
            .collect()
    }

    // One rejection per Driveway whose kerb cut reaches into the junction, in the placed
    // proof's words (`ZONE-15`).
    fn junction_rejections(&self) -> impl Iterator<Item = Value> + '_ {
        self.anchors
            .iter()
            .enumerate()
            .filter(|(_, a)| a["anchor_type"] == "driveway" && self.in_junction_stretch(a))
            .map(|(index, _)| json!({"anchor":index, "reason":KERB_CUT_IN_JUNCTION, "shape":null}))
    }

    // One entry per freight Driveway of an ordinary asset that lies near a side edge of its lot
    // (`TOOLS-50`), the stronger level only; none blocks export. On a corner lot (`ZONE-16`) or a
    // lot facing a T's mouth, where that side meets a junction, the street's lanes end at the
    // mouth `JUNCTION_STRETCH_M` beyond the side edge. A kerb cut nearer the edge than that lies
    // in the junction and placement refuses the asset for the lot (`ZONE-23`): a `warning`. A
    // road connection nearer than the mouth plus `CROSSING_JUNCTION_CLEARANCE_M` is reached
    // from its own side of the road only (`PARK-37`): a `note`. Each takes its rule's float
    // slack, so a cut or connection exactly at the limit is clear. A car Driveway is not tested:
    // no placement rule refuses it yet (`ZONE-19`), and on a one-cell (10 m) lot no car
    // Driveway could keep clear of both sides. A corner asset's street corner is a rejection
    // (`junction_rejections`). O(anchors).
    fn side_edge_notes(&self) -> Vec<Value> {
        let Some((outward, half)) = self.street.filter(|_| self.side.is_none()) else {
            return Vec::new();
        };
        let refusal = JUNCTION_STRETCH_M - super::KERB_CUT_MOUTH_SLACK_M;
        let crossing =
            JUNCTION_STRETCH_M + CROSSING_JUNCTION_CLEARANCE_M - CROSSING_CLEARANCE_SLACK_M;
        let sides = [crate::assets::CornerSide::Right, crate::assets::CornerSide::Left].map(
            |hand| {
                let [x, z] = hand.side_axis([outward.x, outward.y]);
                (hand.name(), Vector2::new(x, z))
            },
        );
        let mut notes = Vec::new();
        for (index, a) in self.anchors.iter().enumerate() {
            if a["anchor_type"] != "driveway" || !is_freight_class(a["vehicle_class"].as_str()) {
                continue;
            }
            let position = vector(&a["position"]);
            let half_width = number(a, "width_m", DEFAULT_DRIVEWAY_WIDTH_M) * 0.5;
            // The road connection's distance from each side edge, measured along the frontage.
            let from =
                sides.map(|(name, axis)| (name, edge_distance(axis, half) - position.dot(axis)));
            // The side or sides nearer than `limit` once `width` is taken off, as (the words
            // for them, then for the distance's reference), and the nearest such distance.
            let near = |limit: f32, width: f32| {
                let hit: Vec<_> = from.iter().filter(|&&(_, d)| d - width < limit).collect();
                let nearest = hit.iter().map(|&&(_, d)| d - width).reduce(f32::min)?;
                let side = match hit.as_slice() {
                    [(name, _)] => (format!("the lot's {name} side"), "it"),
                    _ => ("both sides of the lot".to_owned(), "the nearer"),
                };
                Some((side, nearest))
            };
            let name = a["name"].as_str().unwrap_or_default().trim();
            let driveway = if name.is_empty() {
                "A truck driveway".to_owned()
            } else {
                format!("Truck driveway '{name}'")
            };
            let (level, reason) = if let Some(((side, it), cut)) = near(refusal, half_width) {
                let reason = format!(
                    "{driveway} is within {JUNCTION_STRETCH_M} m of {side} (its kerb cut \
                     {cut:.1} m from {it}): on a corner lot where that side meets a junction the \
                     kerb cut lies in the junction, and the game will not build this asset there \
                     (ZONE-23)"
                );
                ("warning", reason)
            } else if let Some(((side, it), connection)) = near(crossing, 0.0) {
                let reason = format!(
                    "{driveway} is within {} m of {side} (its road connection {connection:.1} m \
                     from {it}): on a corner lot where that side meets a junction, vehicles can \
                     only turn right into and out of it (PARK-37)",
                    JUNCTION_STRETCH_M + CROSSING_JUNCTION_CLEARANCE_M
                );
                ("note", reason)
            } else {
                continue;
            };
            notes.push(json!({"anchor":index, "reason":reason, "shape":null, "blocks":false,
                "level":level}));
        }
        notes
    }

    fn collision(&self, class: ProofClass) -> impl Fn(&[Vector2]) -> bool + '_ {
        move |foot| {
            self.walls[class as usize]
                .iter()
                .any(|wall| overlaps(foot, wall))
        }
    }

    // Every parking anchor's proof as the placed lot runs it, in anchor order: (anchor index,
    // bay, its spot or its rejection). A spot's kind is `street` from the street edge,
    // `straight` from a Driveway, `auto` along the drive lines (`PARK-24`) or `yours` along its
    // own route (`PARK-26`, on any lot: `car_routes` governs only the automatic routes). A
    // drive-line route whose points are the straight path's reads `straight`: it is drawn the
    // same.
    fn car_spots(&self) -> Vec<(usize, AnchorBay, Result<CarSpot, Rejection>)> {
        let parking = self.bays("parking", |_| true);
        let bays: Vec<_> = parking.iter().map(|&(_, bay)| bay).collect();
        let footprints: Vec<_> = bays
            .iter()
            .map(|b| rectangle(b.pos, b.forward, b.width, b.length))
            .collect();
        let has_driveway = self.anchors.iter().any(|a| a["anchor_type"] == "driveway");
        let (paths, inward): (Vec<_>, Vec<_>) = self
            .driveway_paths(ProofClass::Car, |_| true)
            .into_iter()
            .map(|(_, path, inward)| (path, inward))
            .unzip();
        // The editor proves in the lot's own frame, whose axes are x and z.
        let lines = (!self.direct).then_some(DriveLines {
            inward: &inward,
            axes: [Vector2::new(1.0, 0.0), Vector2::new(0.0, 1.0)],
        });
        let collision = self.collision(ProofClass::Car);
        parking
            .iter()
            .enumerate()
            .map(|(slot, &(index, bay))| {
                let own = waypoints(&self.anchors[index], "route_in");
                if !own.is_empty() {
                    let proof = validate_car_route(
                        slot,
                        &bays,
                        &footprints,
                        &self.support,
                        has_driveway,
                        &paths,
                        &inward,
                        &own,
                        &collision,
                    )
                    .map(|(route, gate)| CarSpot {
                        route,
                        kind: "yours",
                        gate: Some(gate),
                    });
                    return (index, bay, proof);
                }
                let entry = bay.pos - bay.forward * (bay.length * 0.5);
                // The street side of the edge is assumed open; the placed building's inspector
                // reports the real road connection.
                let opens = |outward: Vector2, half: Vector2| {
                    opens_onto_street(entry, bay.forward, outward, half)
                };
                let street = self
                    .street
                    .filter(|&(outward, half)| {
                        opens(outward, half) || self.side.is_some_and(|side| opens(side, half))
                    })
                    .map(|_| entry - bay.forward * STREET_APPROACH_M);
                let proof = validate_bay(
                    ProofClass::Car,
                    slot,
                    &bays,
                    &footprints,
                    &[],
                    &self.support,
                    has_driveway,
                    &paths,
                    street,
                    lines,
                    &collision,
                )
                .map(|(path, gate)| CarSpot {
                    route: path.to_vec(),
                    kind: match gate {
                        None => "street",
                        Some(gate) if path[1] == paths[gate][1] => "straight",
                        Some(_) => "auto",
                    },
                    gate,
                });
                (index, bay, proof)
            })
            .collect()
    }

    // The car payload: one rejection per parking anchor the placed proof would reject; and the
    // spots, one per parking anchor it accepts (`PARK-24`): its route, the line its car is drawn
    // along (`drawn`, `PARK-29`), its kind (`car_spots`),
    // its Driveway's index among the usable ones (none for a street spot) and the turn envelopes
    // its proof checked.
    fn car_payload(&self, paint: &mut Vec<PaintPlace>) -> (Map<String, Value>, Vec<Value>) {
        let mut spots = Vec::new();
        let mut rejected = Vec::new();
        for (index, bay, proof) in self.car_spots() {
            match proof {
                Ok(spot) => {
                    // A street spot is proven by its edge alone, with no envelope.
                    let envelopes: Vec<_> = (spot.kind != "street")
                        .then(|| car_envelopes(&spot.route, bay.forward, spot.kind == "straight"))
                        .into_iter()
                        .flatten()
                        .map(|shape| shape.map(point).to_vec())
                        .collect();
                    let route: Vec<_> = spot.route.iter().copied().map(point).collect();
                    // The line its car is drawn along, each bend an arc (`PARK-29`).
                    let drawn: Vec<_> = crate::simulation::parking::turns::rounded_line(
                        &spot.route,
                        crate::simulation::parking::turns::CAR_TURN_RADIUS_M,
                    )
                    .into_iter()
                    .map(point)
                    .collect();
                    spots.push(json!({"anchor":index, "route":route, "drawn":drawn,
                        "kind":spot.kind, "gate":spot.gate, "envelopes":envelopes}));
                    paint.push(paint_place(&bay, false));
                }
                Err(rejection) => rejected.push(rejection_json(index, rejection)),
            }
        }
        rejected.extend(self.junction_rejections());
        let mut payload = Map::new();
        payload.insert("rejected".into(), Value::Array(rejected));
        payload.insert(
            "frontage_check".into(),
            "Road connection checked in the placed building inspector".into(),
        );
        (payload, spots)
    }

    // The dock payload, `None` for an asset with no truck's loading bay and no passage, so an
    // asset without either gets the car payload alone. Each loading bay is a dock with its
    // route, or a rejection that blocks export only when the asset has a gate; without one it
    // is a note. As `lot_proof`: no loading bay is proven without a freight Driveway, and every
    // dock arrives through the building's one gate.
    fn dock_payload(&self, paint: &mut Vec<PaintPlace>) -> Option<Map<String, Value>> {
        let docks = self.bays("loading_bay", |a| is_dock_class(a["vehicle_class"].as_str()));
        let has_passage = self.parts.iter().any(|p| !p.passages.is_empty());
        if docks.is_empty() && !has_passage && self.passage_errors.is_empty() {
            return None;
        }
        let freight = ProofClass::Freight;
        let freight_driveway = |a: &Value| {
            a["anchor_type"] == "driveway" && is_freight_class(a["vehicle_class"].as_str())
        };
        let has_freight_driveway = self.anchors.iter().any(freight_driveway);
        let has_gate = self.anchors.iter().any(|a| {
            freight_driveway(a)
                && number(a, "width_m", DEFAULT_DRIVEWAY_WIDTH_M) >= freight.proof().min_gate
        });
        let mut routes = Vec::new();
        let mut rejected = Vec::new();
        if has_freight_driveway {
            let bays: Vec<_> = docks.iter().map(|&(_, bay)| bay).collect();
            let footprints: Vec<_> = bays
                .iter()
                .map(|b| rectangle(b.pos, b.forward, b.width, b.length))
                .collect();
            // A truck's routes keep off the parking spots.
            let parking: Vec<_> = self
                .bays("parking", |_| true)
                .iter()
                .map(|(_, b)| rectangle(b.pos, b.forward, b.width, b.length))
                .collect();
            let (names, gates): (Vec<_>, Vec<_>) = self
                .driveway_paths(freight, |a| is_freight_class(a["vehicle_class"].as_str()))
                .into_iter()
                .map(|(name, path, _)| (name, path))
                .unzip();
            let ways: Vec<_> = docks
                .iter()
                .map(|&(index, _)| way_input(&self.anchors[index], &names))
                .collect();
            let prove = |slot: usize, only: Option<usize>| {
                validate_dock(
                    slot,
                    &bays,
                    &footprints,
                    &parking,
                    &self.support,
                    has_gate,
                    &gates,
                    only,
                    &ways[slot],
                    self.collision(freight),
                )
            };
            for (slot, (&(index, _), route)) in
                docks.iter().zip(dock_ways(docks.len(), prove)).enumerate()
            {
                match route {
                    Ok(dock) => {
                        paint.push(paint_place(&bays[slot], true));
                        let mut entry = json!({"anchor":index, "route":dock.path.map(point)});
                        // A drive-through's whole ways (`PARK-21`), for drawing and inspection,
                        // with the truck's envelope at each bend the proof checked.
                        if !dock.route_in.is_empty() {
                            entry["route_in"] = json!(dock.route_in.iter().copied().map(point).collect::<Vec<_>>());
                            entry["route_out"] = json!(dock.route_out.iter().copied().map(point).collect::<Vec<_>>());
                            entry["arrive"] = json!(names[dock.arrive]);
                            entry["leave"] = json!(names[dock.leave]);
                            let envelopes: Vec<_> = drive_envelopes(&dock, bays[slot].forward)
                                .into_iter()
                                .map(|shape| shape.map(point).to_vec())
                                .collect();
                            entry["envelopes"] = json!(envelopes);
                        }
                        routes.push(entry);
                    }
                    Err(rejection) => {
                        let mut entry = rejection_json(index, rejection);
                        entry["blocks"] = json!(has_gate);
                        rejected.push(entry);
                    }
                }
            }
        } else {
            rejected.extend(docks.iter().map(|&(index, _)| {
                json!({"anchor":index, "reason":"unused: no freight Driveway", "shape":null, "blocks":false})
            }));
        }
        let mut payload = Map::new();
        payload.insert("docks".into(), Value::Array(routes));
        payload.insert("dock_rejected".into(), Value::Array(rejected));
        payload.insert("passages".into(), Value::Array(self.passages_json()));
        payload.insert("passage_issues".into(), Value::Array(self.passage_issues()));
        Some(payload)
    }

    // A corner asset's streets for the preview (`ZONE-15`), asset-local `[x, z]`: the assumed
    // side street beyond its side edge (`street`, the lot check's support there); the sidewalk's
    // corner rounding inside the lot at its street corner (`rounding`: the corner, then the
    // arc of `SIDEWALK_CORNER_RADIUS_M` from the side edge to the front edge); the junction
    // stretch along both street edges, where no kerb cut may lie (`junction`: two quads
    // `JUNCTION_STRETCH_M` long, one street depth beyond each edge); and the hatch lines of the
    // rounding and the stretches (`hatch`, segments at 45° to the edges). `None` for an
    // ordinary asset. O(1): a fixed number of lines.
    fn corner_json(&self) -> Option<Value> {
        let ((outward, half), side) = (self.street?, self.side?);
        let corner = outward * edge_distance(outward, half) + side * edge_distance(side, half);
        let r = crate::simulation::network::roadbed::SIDEWALK_CORNER_RADIUS_M as f32;
        // Corner frame: `u` from the corner back along an edge (`along`), `v` across it
        // (`across`: into the lot for the rounding, into the street for a stretch).
        let at = |along: Vector2, across: Vector2, u: f32, v: f32| corner - along * u + across * v;
        let mut rounding = vec![point(corner)];
        const ARC_STEPS: usize = 8;
        rounding.extend((0..=ARC_STEPS).map(|step| {
            let angle = std::f32::consts::FRAC_PI_2 * step as f32 / ARC_STEPS as f32;
            let (u, v) = (r - r * angle.cos(), r - r * angle.sin());
            point(at(side, -outward, u, v))
        }));
        let mut hatch = Vec::new();
        // The rounding: lines u + v = c; past c = 2r(1 - 1/√2) the arc's disc (centre (r, r))
        // takes the middle of each line, leaving a piece at either edge.
        let mut c = CORNER_HATCH_STEP_M * 0.5;
        while c < r {
            let reach = r * r * 0.5 - (r - c * 0.5).powi(2);
            let t = if reach > 0.0 { reach.sqrt() } else { 0.0 };
            let ends = [(c, 0.0, c * 0.5 + t), (0.0, c, c * 0.5 - t)];
            for (u0, v0, u1) in ends {
                if reach > 0.0 {
                    let a = at(side, -outward, u0, v0);
                    let b = at(side, -outward, u1, c - u1);
                    hatch.push([point(a), point(b)]);
                }
            }
            if reach <= 0.0 {
                hatch.push([point(at(side, -outward, c, 0.0)), point(at(side, -outward, 0.0, c))]);
            }
            c += CORNER_HATCH_STEP_M;
        }
        // Each street's stretch runs from the corner back along its edge, one street depth out:
        // lines u + w = c clipped to [0, L] x [0, D].
        let (length, depth) = (JUNCTION_STRETCH_M, EDITOR_STREET_DEPTH_M);
        let mut stretch = |street: Vector2, along: Vector2| {
            let mut c = CORNER_HATCH_STEP_M;
            while c < length + depth {
                let (u0, u1) = ((c - depth).max(0.0), c.min(length));
                hatch.push([point(at(along, street, u0, c - u0)), point(at(along, street, u1, c - u1))]);
                c += CORNER_HATCH_STEP_M;
            }
            [(0.0, 0.0), (length, 0.0), (length, depth), (0.0, depth)]
                .map(|(u, w)| point(at(along, street, u, w)))
        };
        let junction = [stretch(outward, side), stretch(side, outward)];
        // The side edge runs along the front axis, the lot's whole extent that way.
        let street = rectangle(
            side * (edge_distance(side, half) + EDITOR_STREET_DEPTH_M * 0.5),
            side,
            2.0 * edge_distance(outward, half),
            EDITOR_STREET_DEPTH_M,
        );
        Some(json!({
            "street": street.map(point),
            "rounding": rounding,
            "junction": junction,
            "hatch": hatch,
        }))
    }

    // Every passage's ground rectangle (no eaves margin), its mouth and far end, for drawing.
    // A passage off a lot axis has no rectangle; manifest validation names it.
    fn passages_json(&self) -> Vec<Value> {
        let mut list = Vec::new();
        for (part_index, part) in self.parts.iter().enumerate() {
            for (index, passage) in part.passages.iter().enumerate() {
                let (Some([min, max]), Some(forward)) = (
                    passage_rectangle(part, passage, false),
                    lot_axis_forward(part, passage),
                ) else {
                    continue;
                };
                let [x, _, z] = passage.position;
                let mouth = part
                    .local_transform()
                    .transform_point3(glam::Vec3::new(x, 0.0, z));
                let mouth = Vector2::new(mouth.x, mouth.z);
                let far = mouth + Vector2::new(forward[0], forward[1]) * passage.length_m;
                list.push(json!({
                    "part": part_index,
                    "index": index,
                    "name": passage.name,
                    "corners": [[min[0], min[1]], [max[0], min[1]], [max[0], max[1]], [min[0], max[1]]],
                    "mouth": point(mouth),
                    "far": point(far),
                    "through": passage.through,
                }));
            }
        }
        list
    }

    // Passages leaving their part's imported bounds by more than the eaves margin, as a pack
    // load refuses them, and passage lists that did not parse.
    fn passage_issues(&self) -> Vec<Value> {
        let bounds = self.parts.iter().enumerate().filter_map(|(index, part)| {
            check_passages_in_bounds(part)
                .err()
                .map(|message| json!({"part": index, "message": message}))
        });
        self.passage_errors
            .iter()
            .map(|(index, error)| {
                json!({"part": index, "message": format!("mesh part {} passages: {error}", index + 1)})
            })
            .chain(bounds)
            .collect()
    }
}

impl EditorLot<'_> {
    // Every part's footprint rings through its transform, asset-local, for drawing (`BUILD-06`):
    // `{part, rings}` per part that has one.
    fn footprints_json(&self) -> Vec<Value> {
        self.parts
            .iter()
            .enumerate()
            .filter(|(_, part)| !part.footprint.is_empty())
            .map(|(index, part)| {
                let rings = crate::assets::asset::walls::footprint_rings(part);
                json!({"part": index, "rings": rings
                    .iter()
                    .map(|ring| ring.iter().map(|p| p.map(|v| v as f32)).collect::<Vec<_>>())
                    .collect::<Vec<_>>()})
            })
            .collect()
    }

    // Footprints that do not parse, break their own rules or leave their part's imported bounds
    // (`BUILD-06`), as manifest validation and a pack load refuse them.
    fn wall_issues(&self) -> Vec<Value> {
        let errors = self.footprint_errors.iter().map(|(index, error)| {
            json!({"part": index, "message": format!("mesh part {} footprint: {error}", index + 1)})
        });
        let rules = self.parts.iter().enumerate().filter_map(|(index, part)| {
            check_footprint_shape(part)
                .and_then(|()| check_footprint_in_bounds(part))
                .err()
                .map(|message| json!({"part": index, "message": message}))
        });
        errors.chain(rules).collect()
    }

    // A note per passage that cuts none of its part's footprint (`BUILD-06`): the footprint
    // already leaves that ground open, so the passage may be a box-era workaround. Never
    // blocking; a lane through open ground inside the ring still cuts it.
    fn wall_notes(&self) -> Vec<Value> {
        let mut notes = Vec::new();
        for (part_index, part) in self.parts.iter().enumerate() {
            for (index, passage) in part.passages.iter().enumerate() {
                if passage_cuts_no_wall(part, index) {
                    notes.push(json!({"part": part_index, "message": format!(
                        "mesh part '{}' passage '{}' cuts none of the part's footprint: the ground it opens is open already",
                        part.name, passage.name
                    )}));
                }
            }
        }
        notes
    }
}

// A loading bay's drive-through as the editor sends it (`PARK-21`): `exit` by name, resolved
// among the usable gates' `names`, and `route_in` and `route_out` as `[x, z]` waypoints in
// asset-local metres. O(waypoints + gates).
fn way_input(anchor: &Value, names: &[&str]) -> DockWayInput {
    DockWayInput {
        route_in: waypoints(anchor, "route_in"),
        route_out: waypoints(anchor, "route_out"),
        exit: anchor["exit"].as_str().map(str::trim).map(|exit| {
            names.iter().position(|&name| name == exit).ok_or_else(|| exit.to_owned())
        }),
    }
}

fn rejection_json(anchor: usize, rejection: Rejection) -> Value {
    let shape = rejection.shape.map(|shape| shape.map(point).to_vec());
    let mut entry = json!({"anchor":anchor, "reason":rejection.reason, "shape":shape});
    // The leg of an authored way the reason names (`PARK-21`), or of the drive-line route a car
    // spot was last tried along (`PARK-24`), and that route itself.
    if let Some(leg) = rejection.leg {
        entry["leg"] = json!(leg.map(point));
    }
    if let Some(route) = rejection.route {
        entry["route"] = json!(route.into_iter().map(point).collect::<Vec<_>>());
    }
    entry
}

// The editor document's `params` as the lot check reads them: the document holds the lot in
// cells, the check its half extents. O(params).
pub(crate) fn document_lot(params: &Value) -> Value {
    let mut params = params.clone();
    if params.get("lot_half_extents").is_none() {
        let half = |key: &str| params[key].as_f64().unwrap_or(1.0) * 5.0;
        params["lot_half_extents"] = json!([half("lot_width_cells"), half("lot_depth_cells")]);
    }
    params
}

/// The waypoints the asset editor's arc helper inserts into loading bay `anchor`'s way in
/// (`way_in`) or way out (`PARK-21`), or into a parking spot's own route (`PARK-26`, a way in
/// only), after waypoint `after` (`None`: the last), as [`arc_waypoints`] lays them from that
/// point and the heading of the leg arriving at it, every bend under the class's limit (15° for
/// a truck, 30° for a car). The leg before the way's first waypoint comes from the stop along the
/// bay (way out), from the arrival gate's road connection to its approach (a loading bay's way
/// in: the first usable freight Driveway in anchor order that is not the bay's exit, else the
/// exit itself when it is the only one, on the assumed straight street), or from the road
/// connection of the car Driveway the spot's route starts at (the first usable one waypoint 1
/// lies straight ahead of, else the first usable one); with no waypoint a bay's arc starts at
/// the stop or the approach, and a spot without its own route has none to continue. `params` is
/// the editor document's. Returns the index to insert at and the points. O(anchors + waypoints +
/// chords); an edit boundary.
pub(crate) fn route_arc(
    params: &Value,
    anchor: usize,
    way_in: bool,
    after: Option<usize>,
    radius: f32,
    angle_deg: f32,
    left: bool,
) -> Result<(usize, Vec<[f32; 2]>), String> {
    let params = document_lot(params);
    let lot = EditorLot::parse(&params, &[]);
    let a = lot.anchors.get(anchor).ok_or("The loading bay no longer exists")?;
    let car = a["anchor_type"] == "parking";
    let waypoints = waypoints(a, if way_in { "route_in" } else { "route_out" });
    let at = after.map_or(waypoints.len(), |i| (i + 1).min(waypoints.len()));
    // The way's points before the inserted ones: what leads to the way's first waypoint, then
    // the waypoints up to `at`.
    let lead = if car {
        if !way_in || waypoints.is_empty() {
            return Err("Choose Edit this route first: an arc continues a parking spot's own way in".into());
        }
        let gates = lot.driveway_paths(ProofClass::Car, |_| true);
        let (_, [connection, _], _) = gates
            .iter()
            .find(|&&(_, path, inward)| starts_at(path, inward, waypoints[0]))
            .or(gates.first())
            .ok_or("Add a car Driveway at the street edge first: a spot's route starts at one")?;
        vec![*connection]
    } else if way_in {
        let exit = a["exit"].as_str().map(str::trim).unwrap_or_default();
        let freight = ProofClass::Freight;
        let gates = lot.driveway_paths(freight, |d| is_freight_class(d["vehicle_class"].as_str()));
        // The proof arrives through any usable gate, the exit included: a gate other than the
        // exit when the asset has one, else the exit itself (one gate both ways).
        let (_, [connection, approach], _) = gates
            .iter()
            .find(|(name, ..)| exit.is_empty() || *name != exit)
            .or(gates.first())
            .ok_or("Add a freight Driveway at the street edge first: a way in starts at its approach")?;
        vec![*connection, *approach]
    } else {
        let forward = vector(&a["forward"]).normalized();
        let stop = vector(&a["position"]) + forward * (number(a, "length_m", 5.0) * 0.5);
        vec![stop - forward, stop]
    };
    let mut points = lead;
    points.extend_from_slice(&waypoints[..at]);
    let n = points.len();
    let start = points[n - 1];
    let class = if car { ProofClass::Car } else { ProofClass::Freight };
    let limit = class.proof().bend_limit_deg;
    let arc = arc_waypoints(start, start - points[n - 2], radius, angle_deg, left, limit)?;
    if waypoints.len() + arc.len() > crate::assets::asset::validation::MAX_ROUTE_POINTS - 3 {
        return Err(format!(
            "A way holds at most {} waypoints",
            crate::assets::asset::validation::MAX_ROUTE_POINTS - 3
        ));
    }
    Ok((at, arc.into_iter().map(point).collect()))
}

/// The waypoints "Edit this route" gives parking spot `anchor` (`PARK-26`): the inner points of
/// the route the lot check shows for it (its proven route; when it is rejected, the drive-line
/// route last tried, else the straight path through the first usable car Driveway), rounded to
/// 0.1 mm as an authored TOML holds them. Refused for a spot that already has its own route, a
/// spot driven straight in from the street, and a lot without a usable car Driveway. `params` is
/// the editor document's, `part_bounds` six floats per mesh part. O(the lot check).
pub(crate) fn car_route_to_pin(
    params: &Value,
    part_bounds: &[f32],
    anchor: usize,
) -> Result<Vec<[f64; 2]>, String> {
    let params = document_lot(params);
    let lot = EditorLot::parse(&params, part_bounds);
    let a = lot.anchors.get(anchor).ok_or("The parking spot no longer exists")?;
    if a["anchor_type"] != "parking" {
        return Err("Only a parking spot's route is edited this way".into());
    }
    if !waypoints(a, "route_in").is_empty() {
        return Err("This spot already follows its own route".into());
    }
    let (_, bay, proof) = lot
        .car_spots()
        .into_iter()
        .find(|&(index, ..)| index == anchor)
        .ok_or("The parking spot no longer exists")?;
    let route = match proof {
        Ok(spot) if spot.kind == "street" => {
            return Err("This spot opens onto the street: a car drives straight in from the road, so it has no route to edit".into());
        }
        Ok(spot) => spot.route,
        Err(Rejection {
            route: Some(route), ..
        }) => route,
        Err(_) => {
            let row = ProofClass::Car.proof();
            let (_, [connection, approach], _) = *lot
                .driveway_paths(ProofClass::Car, |_| true)
                .first()
                .ok_or("Add a car Driveway at the street edge first: a spot's route starts at one")?;
            let aisle = bay.pos - bay.forward * (bay.length * 0.5 + row.lead);
            vec![connection, approach, aisle, bay.pos]
        }
    };
    let round = |v: f32| (f64::from(v) * 10_000.0).round() / 10_000.0;
    Ok(route[1..route.len() - 1]
        .iter()
        .map(|p| [round(p.x), round(p.y)])
        .collect())
}

/// The asset editor's car rejections (the car half of [`editor_lot_payload`], which the
/// fixtures' recorded digest reads): one `{anchor, reason, shape}` per parking anchor the
/// placed proof would reject, on an assumed straight street (`PARK-18`). `part_bounds` is six
/// floats per mesh part, its imported mesh-root bounds (none: no walls). O(A²D + AD × local
/// polygon overlay work) for A bays and D driveways, independent of city size.
#[cfg(test)]
pub(crate) fn editor_payload(params: &Value, part_bounds: &[f32]) -> Value {
    Value::Object(EditorLot::parse(params, part_bounds).car_payload(&mut Vec::new()).0)
}

/// The editor document's lot-check keys for a building `manifest`, as the editor opens and
/// sends them: the document's access points with their waypoints, `stand` and `exit`, paving,
/// mesh parts and lot (`car_routes` only on a pinned lot, `PARK-24`), or `None` for an asset
/// that is no building. Before `TOOLS-52` it dropped the waypoints, `stand` and `exit`, so a
/// dock or spot proven only along its own route read as rejected (`PARK-39`). O(manifest).
#[cfg(test)]
pub(crate) fn editor_params(manifest: &crate::assets::AssetManifest) -> Option<Value> {
    manifest.building.as_ref()?;
    Some(document_lot(&crate::nodes::sim::asset_export::manifest_document("", manifest)))
}

/// The car rejections with the side-edge notes of an ordinary asset's freight Driveways
/// (`TOOLS-50`: `blocks` false, `level` `warning` or `note`), the accepted spots' routes
/// (`spots`, `PARK-24`) and, for an asset with a truck's loading bay or a passage, its docks'
/// routes, its loading bays' rejections (`blocks` only when it has a freight gate), its
/// passages' rectangles and their issues (`PARK-19`); and the bay paint of the accepted spots
/// and docks (`paint_rows`, `PARK-30`), the game's own instance rows on the flat lot at height 0
/// (12 floats a line), and the paving edges (`edge_rows`, `RENDER-83`), the game's own planner's
/// rows there (16 floats a piece). Same bound, with docks for bays, plus the edges' planning.
pub(crate) fn editor_lot_payload(params: &Value, part_bounds: &[f32]) -> Value {
    let lot = EditorLot::parse(params, part_bounds);
    let mut paint = Vec::new();
    let (mut payload, spots) = lot.car_payload(&mut paint);
    // An ordinary asset's freight Driveways by a side edge (`TOOLS-50`): non-blocking entries
    // the editor shows as notes, kept out of the car half the fixtures' digest reads.
    if let Some(Value::Array(rejected)) = payload.get_mut("rejected") {
        rejected.extend(lot.side_edge_notes());
    }
    payload.insert("spots".into(), Value::Array(spots));
    payload.extend(lot.dock_payload(&mut paint).into_iter().flatten());
    let mut rows = Vec::new();
    paint_rows(&paint_segments(paint), |_, _| 0.0, &mut rows);
    payload.insert("paint_rows".into(), json!(rows));
    payload.insert("edge_rows".into(), json!(lot.edge_rows(params)));
    if let Some(corner) = lot.corner_json() {
        payload.insert("corner".into(), corner);
    }
    // The footprints and their issues and notes (`BUILD-06`), only where there are any, so an
    // asset without the key keeps its payload.
    for (key, list) in [
        ("footprints", lot.footprints_json()),
        ("wall_issues", lot.wall_issues()),
        ("wall_notes", lot.wall_notes()),
    ] {
        if !list.is_empty() {
            payload.insert(key.into(), Value::Array(list));
        }
    }
    Value::Object(payload)
}

impl EditorLot<'_> {
    // The paving edges a placed lot of this asset plans, laid on level ground (`RENDER-83`):
    // the game's planner and rows over the paving (each surface's `edge`, absent: its material's
    // default), the mesh parts' walls, the Driveways, the entrance walk to the street edge and
    // the assumed streets as the road, cut at their edge. Asset-local rows at height 0.
    // O(the planner's bound + pieces).
    fn edge_rows(&self, params: &Value) -> Vec<f32> {
        let mut rows = Vec::new();
        let stretches = self.edge_stretches(params);
        crate::simulation::buildings::allocator::edging::edge_rows(
            &stretches,
            |_, _, _| 0.0,
            |_| true,
            &mut rows,
        );
        rows
    }

    // The stretches of `edge_rows`, planned on the flat lot. O(the planner's bound).
    fn edge_stretches(
        &self,
        params: &Value,
    ) -> Vec<crate::simulation::buildings::allocator::edging::EdgeStretch> {
        use crate::assets::{SiteSurfaceEdge, SiteSurfaceMaterial};
        use crate::simulation::buildings::allocator::edging::{self, EdgeSite};
        let mut surfaces = Vec::new();
        let mut kinds = Vec::new();
        for surface in params["site_surfaces"].as_array().into_iter().flatten() {
            let material = match surface["material"].as_str() {
                Some("asphalt") => SiteSurfaceMaterial::Asphalt,
                Some("concrete") => SiteSurfaceMaterial::Concrete,
                _ => continue,
            };
            kinds.push(match surface["edge"].as_str() {
                Some("kerb") => SiteSurfaceEdge::Kerb,
                Some("flush") => SiteSurfaceEdge::Flush,
                Some("none") => SiteSurfaceEdge::None,
                _ if material == SiteSurfaceMaterial::Asphalt => SiteSurfaceEdge::Kerb,
                _ => SiteSurfaceEdge::Flush,
            });
            let vertices_world = waypoints(surface, "vertices");
            surfaces.push(crate::simulation::buildings::allocator::BuildingSiteSurfaceClient {
                material,
                setback: false,
                name: String::new(),
                vertices_world,
            });
        }
        // The yard's walls as a placed site keeps them (`BUILD-06` F3): the footprints uncut, or
        // the boxes, clockwise.
        let yard = asset_walls(&self.parts, ProofClass::ALL.map(|c| c.proof().clear_height))
            .map(|walls| walls.placed(|[x, z]| Vector2::new(x, z)));
        let walls: Vec<&[Vector2]> = yard.iter().flat_map(|walls| walls.yard()).collect();
        let driveways: Vec<[Vector2; 4]> = (self.anchors.iter())
            .filter(|a| a["anchor_type"] == "driveway")
            .filter_map(|a| {
                let (width, length) =
                    crate::assets::asset::validation::driveway_extent(number(a, "width_m", 0.0));
                let rect = crate::assets::asset::validation::anchor_rectangle(
                    triple(&a["position"], [0.0; 3]),
                    triple(&a["forward"], [0.0; 3]),
                    width,
                    length,
                )?;
                Some(rect.map(|[x, z]| Vector2::new(x, z)))
            })
            .collect();
        let mut mains = self
            .anchors
            .iter()
            .filter(|a| a["anchor_type"] == "entrance" && a["name"] == "main");
        let main = mains.next().filter(|_| mains.next().is_none());
        let entrance_walk = main.zip(self.street).and_then(|(door, (outward, half))| {
            let door = vector(&door["position"]);
            let run = edge_distance(outward, half) - door.dot(outward);
            (run > 0.0).then(|| [door, door + outward * run])
        });
        let seams: Vec<[Vector2; 2]> = (self.streets.iter())
            .flat_map(|road| (0..4).map(move |i| [road[i], road[(i + 1) % 4]]))
            .collect();
        let streets = &self.streets;
        let on_road = |p: Vector2| {
            streets.iter().any(|road| {
                crate::simulation::buildings::allocator::site_footprint_contains(road, p)
            })
        };
        edging::plan_edges(&EdgeSite {
            surfaces: &surfaces,
            kinds: &kinds,
            other_paving: &[],
            walls: &walls,
            driveways: &driveways,
            entrance_walk,
            road_seams: &seams,
            on_road: &on_road,
        })
    }
}

/// The paving edges the editor plans for the asset `params` describes (`editor_lot_payload`'s
/// `edge_rows` before they are laid on level ground; tests compare them with a placed lot's).
#[cfg(test)]
pub(crate) fn editor_lot_edges(
    params: &Value,
    part_bounds: &[f32],
) -> Vec<crate::simulation::buildings::allocator::edging::EdgeStretch> {
    EditorLot::parse(params, part_bounds).edge_stretches(params)
}

// An accepted spot's or dock's paint rectangle, in asset-local XZ.
fn paint_place(bay: &AnchorBay, dock: bool) -> PaintPlace {
    PaintPlace::from_forward(
        [bay.pos.x, bay.pos.y],
        [bay.forward.x, bay.forward.y],
        bay.width,
        bay.length,
        dock,
    )
}

#[cfg(test)]
mod tests;
