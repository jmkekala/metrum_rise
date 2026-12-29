// SPDX-License-Identifier: GPL-3.0-or-later

//! The paved sites of installed packs as the paving's pure planners take them (`RENDER-83`,
//! `RENDER-108`): every building's authored site and the plots its recipe makes, each alone on
//! level land with a road along its lot's front line, placed at eight turns. Read where they
//! are: `PAVING_MODS` names a folder of packs. Test support only.

use super::super::Site;
use super::BuildingSiteSurfaceClient;
use super::edging::{EdgeSite, STRIDE, edge_rows, laid_edge, plan_edges};
use super::outline::Standing;
use super::query::site_footprint_contains;
use crate::assets::asset::validation::site_anchor_footprint;
use crate::assets::authoring::glb_bounds::glb_bounds;
use crate::assets::scanner::scan_pack_dir;
use crate::assets::{AnchorType, AssetRegistry, SiteSurfaceEdge};
use crate::simulation::parcels::hash::fnv1a;
use crate::simulation::parcels::plot::PlotChoice;
use crate::simulation::parking::validation::{ProofClass, editor_lot_payload, editor_params};
use godot::prelude::Vector2;
use std::path::Path;

/// How many turns [`PackSite::placed`] takes, an eighth of a circle and one degree apart, so no
/// turn but the first lies on the axes.
pub(super) const TURNS: usize = 8;
// How deep the road along the front is, and how far past the lot it runs, metres.
const ROAD_M: f32 = 20.0;

/// One paved site, asset-local.
pub(super) struct PackSite {
    /// The asset, and the plot choice of a recipe's site.
    pub(super) name: String,
    /// Whether a recipe made the site.
    pub(super) generated: bool,
    /// The paving in authored order.
    pub(super) surfaces: Vec<BuildingSiteSurfaceClient>,
    /// Whether the asset is a home.
    pub(super) home: bool,
    /// Each surface's edge kind as the game lays it.
    pub(super) kinds: Vec<SiteSurfaceEdge>,
    walls: Vec<Vec<Vector2>>,
    driveways: Vec<[Vector2; 4]>,
    /// What stands on the paving ([`Site::standing_on_paving`]).
    pub(super) standing: Vec<[Vector2; 4]>,
    /// The lot's corners.
    pub(super) lot: [Vector2; 4],
    /// The strips cars and trucks drive over the lot, a body wide, one a stretch of each way.
    pub(super) lanes: Vec<[Vector2; 4]>,
    entrance_walk: Option<[Vector2; 2]>,
    road: [Vector2; 4],
}

impl PackSite {
    fn read(name: String, site: &Site<'_>) -> Option<PackSite> {
        if site.surfaces.is_empty() {
            return None;
        }
        let v = |[x, z]: [f32; 2]| Vector2::new(x, z);
        let rects = |kinds: &[AnchorType]| {
            (site.anchors.iter())
                .filter(|a| kinds.contains(&a.anchor_type))
                .filter_map(site_anchor_footprint)
                .map(|corners| corners.map(v))
                .collect()
        };
        let manifest = &site.asset.manifest;
        let [x, _, z] = manifest.building_frontage_forward();
        let outward = Vector2::new(x, z).normalized();
        let along = Vector2::new(-outward.y, outward.x);
        let lot = site.lot(10.0);
        let corners = [
            lot.min,
            [lot.max[0], lot.min[1]],
            lot.max,
            [lot.min[0], lot.max[1]],
        ]
        .map(v);
        let reach = |d: Vector2| corners.iter().map(|c| c.dot(d)).fold(f32::MIN, f32::max);
        let front = reach(outward);
        let (a, b) = (-reach(-along) - ROAD_M, reach(along) + ROAD_M);
        let at = |s: f32, t: f32| along * s + outward * t;
        let door = site
            .main_entrance()
            .map(|a| v([a.position[0], a.position[2]]));
        Some(PackSite {
            name,
            generated: site.is_generated(),
            surfaces: (site.surfaces.iter())
                .map(|s| BuildingSiteSurfaceClient {
                    material: s.material,
                    setback: s.setback,
                    name: s.name.clone(),
                    vertices_world: s.vertices.iter().copied().map(v).collect(),
                })
                .collect(),
            home: manifest.is_home(),
            kinds: (site.surfaces.iter())
                .map(|s| laid_edge(s.edge_kind(), manifest.is_home()))
                .collect(),
            walls: (site.asset.walls.iter())
                .flat_map(|walls| {
                    walls
                        .placed(v)
                        .yard()
                        .map(<[_]>::to_vec)
                        .collect::<Vec<_>>()
                })
                .collect(),
            driveways: rects(&[AnchorType::Driveway]),
            standing: site.standing_on_paving().map(|corners| corners.map(v)).collect(),
            lot: corners,
            lanes: lanes(site),
            entrance_walk: door
                .filter(|door| front > door.dot(outward))
                .map(|door| [door, door + outward * (front - door.dot(outward))]),
            road: [
                at(a, front),
                at(b, front),
                at(b, front + ROAD_M),
                at(a, front + ROAD_M),
            ],
        })
    }

    /// Where turn `turn` of [`TURNS`] puts the site's point `p`, away from the world's origin.
    pub(super) fn at(turn: usize, p: Vector2) -> Vector2 {
        let angle = (turn as f32 * (360.0 / TURNS as f32 + 1.0)).to_radians();
        let (sin, cos) = angle.sin_cos();
        let centre = Vector2::new(1812.37, -955.81) * (turn as f32 / TURNS as f32);
        centre + Vector2::new(p.x * cos - p.y * sin, p.x * sin + p.y * cos)
    }

    /// The site at turn `turn`.
    pub(super) fn placed(&self, turn: usize) -> PackSite {
        let at = |p: Vector2| Self::at(turn, p);
        PackSite {
            name: self.name.clone(),
            generated: self.generated,
            surfaces: (self.surfaces.iter())
                .map(|s| BuildingSiteSurfaceClient {
                    vertices_world: s.vertices_world.iter().copied().map(at).collect(),
                    ..s.clone()
                })
                .collect(),
            home: self.home,
            kinds: self.kinds.clone(),
            walls: (self.walls.iter())
                .map(|w| w.iter().copied().map(at).collect())
                .collect(),
            driveways: self.driveways.iter().map(|d| d.map(at)).collect(),
            standing: self.standing.iter().map(|d| d.map(at)).collect(),
            lot: self.lot.map(at),
            lanes: self.lanes.iter().map(|d| d.map(at)).collect(),
            entrance_walk: self.entrance_walk.map(|w| w.map(at)),
            road: self.road.map(at),
        }
    }

    /// Hands `f` the site as the planners take it.
    pub(super) fn with<T>(&self, f: impl FnOnce(&EdgeSite<'_>, Standing<'_>) -> T) -> T {
        let walls: Vec<&[Vector2]> = self.walls.iter().map(|w| &w[..]).collect();
        let seams: Vec<[Vector2; 2]> = (0..4)
            .map(|i| [self.road[i], self.road[(i + 1) % 4]])
            .collect();
        let on_road = |p: Vector2| site_footprint_contains(&self.road, p);
        f(
            &EdgeSite {
                surfaces: &self.surfaces,
                kinds: &self.kinds,
                other_paving: &[],
                walls: &walls,
                driveways: &self.driveways,
                entrance_walk: self.entrance_walk,
                road_seams: &seams,
                on_road: &on_road,
            },
            Standing { on_paving: &self.standing, lot: Some(self.lot) },
        )
    }
}

// The ways the lot check proves over `site` on a straight street along its front, as they are
// drawn, each stretch a rectangle of its vehicle's width.
fn lanes(site: &Site<'_>) -> Vec<[Vector2; 4]> {
    let manifest = &site.asset.manifest;
    let lot = site.lot(10.0);
    let centre = lot.centre();
    // The lot check takes a lot centred on the origin.
    let mut anchors = Vec::new();
    for a in site.anchors.iter() {
        let shift = |p: [f32; 2]| [p[0] - centre[0], p[1] - centre[1]];
        let [x, z] = shift([a.position[0], a.position[2]]);
        let ways = |way: &[[f32; 2]]| way.iter().copied().map(shift).collect::<Vec<_>>();
        anchors.push(serde_json::json!({
            "anchor_type": match a.anchor_type {
                AnchorType::Driveway => "driveway",
                AnchorType::Parking => "parking",
                AnchorType::LoadingBay => "loading_bay",
                _ => "other",
            },
            "name": a.name, "position": [x, 0.0, z], "forward": a.forward,
            "width_m": a.width_m, "length_m": a.length_m, "vehicle_class": a.vehicle_class,
            "route_in": ways(&a.route_in), "route_out": ways(&a.route_out), "exit": a.exit,
        }));
    }
    let shifted: Vec<_> = (site.surfaces.iter())
        .map(|s| {
            let vertices: Vec<_> =
                s.vertices.iter().map(|p| [p[0] - centre[0], p[1] - centre[1]]).collect();
            serde_json::json!({"material": "asphalt", "vertices": vertices})
        })
        .collect();
    let mut parts = editor_params(manifest).map_or_else(Default::default, |p| p["mesh_parts"].clone());
    for part in parts.as_array_mut().into_iter().flatten() {
        for (axis, c) in [(0, centre[0]), (2, centre[1])] {
            part["position"][axis] =
                (part["position"][axis].as_f64().unwrap_or(0.0) - f64::from(c)).into();
        }
    }
    let bounds: Vec<f32> = (manifest.mesh_parts.iter())
        .flat_map(|p| p.imported_bounds.unwrap_or_default().into_iter().flatten())
        .collect();
    let params = serde_json::json!({"anchors": anchors, "site_surfaces": shifted,
        "mesh_parts": parts, "frontage_forward": manifest.building_frontage_forward(),
        "lot_half_extents": lot.half_size()});
    let payload = editor_lot_payload(&params, &bounds);
    let mut out = Vec::new();
    let mut way = |points: &serde_json::Value, width: f32| {
        let points: Vec<Vector2> = (points.as_array().into_iter().flatten())
            .map(|p| {
                let at = |i: usize| p[i].as_f64().unwrap_or(0.0) as f32 + centre[i];
                Vector2::new(at(0), at(1))
            })
            .collect();
        for leg in points.windows(2) {
            let along = leg[1] - leg[0];
            if along.length() > 1.0e-3 {
                let side = Vector2::new(-along.y, along.x).normalized() * (width * 0.5);
                out.push([leg[0] - side, leg[1] - side, leg[1] + side, leg[0] + side]);
            }
        }
    };
    let width = |class: ProofClass| class.proof().body_width;
    for spot in payload["spots"].as_array().into_iter().flatten() {
        way(&spot["drawn"], width(ProofClass::Car));
    }
    for dock in payload["docks"].as_array().into_iter().flatten() {
        // A truck and trailer's line is proven for the truck ahead.
        for key in ["route", "route_in", "route_out"] {
            way(&dock[key], width(ProofClass::Freight));
        }
    }
    out
}

/// Every paved site of the packs in the folder `mods`, by asset id, the authored site first.
pub(super) fn pack_sites(mods: &Path) -> Vec<PackSite> {
    let mut registry = AssetRegistry::new();
    for scanned in scan_pack_dir(mods).packs {
        for (mut manifest, dir) in scanned.assets {
            if manifest.site_surfaces.is_empty() && manifest.building.is_none() {
                continue;
            }
            for part in &mut manifest.mesh_parts {
                part.imported_bounds = glb_bounds(&Path::new(&dir).join(&part.lods[0].file)).ok();
            }
            registry.register(&scanned.pack.pack_id, manifest, dir);
        }
    }
    let mut ids: Vec<&str> = registry.qualified_ids().collect();
    ids.sort_unstable();
    let mut sites = Vec::new();
    for id in ids {
        let entry = registry.get(id).expect("a registered asset");
        sites.extend(PackSite::read(id.to_owned(), &Site::of_asset(entry)));
        let mut seen: Vec<*const crate::assets::SiteSurface> = Vec::new();
        for byte in 0..=u8::MAX {
            let made = PlotChoice::from_byte(byte).and_then(|c| Site::generated(entry, c));
            // one site may serve several choices
            if let Some(site) = made.filter(|s| !seen.contains(&s.surfaces.as_ptr())) {
                seen.push(site.surfaces.as_ptr());
                sites.extend(PackSite::read(format!("{id} plot {byte}"), &site));
            }
        }
    }
    sites
}

// The kerb rows of every pack site at every turn, on level and on tilted ground, as one hash a
// kind of site: a change of the planner that must not move a kerb gives the same two.
#[test]
#[ignore = "record: PAVING_MODS=<folder of packs> cargo test --lib paving_pack -- --ignored --nocapture"]
fn record_the_packs_kerb_rows() {
    let mods = std::env::var_os("PAVING_MODS").expect("PAVING_MODS names a folder of packs");
    let packs = pack_sites(Path::new(&mods));
    for generated in [false, true] {
        let (mut bytes, mut stretches, mut sites) = (Vec::new(), 0, 0);
        for site in packs.iter().filter(|s| s.generated == generated) {
            sites += 1;
            for turn in 0..TURNS {
                let planned = site.placed(turn).with(|edges, _| plan_edges(edges));
                stretches += planned.len();
                for tilt in [0.0, 0.07] {
                    let mut rows = Vec::new();
                    let height = |_, x: f32, z: f32| (x * 0.6).sin() * tilt + z * tilt;
                    edge_rows(&planned, height, |_| false, &mut rows);
                    bytes.extend(rows.iter().flat_map(|f| f.to_bits().to_le_bytes()));
                }
            }
        }
        println!(
            "generated {generated}: {sites} sites, {stretches} stretches, {} rows, hash {:016x}",
            bytes.len() / 4 / STRIDE,
            fnv1a(&bytes)
        );
    }
}
