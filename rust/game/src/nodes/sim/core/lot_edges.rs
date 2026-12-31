// SPDX-License-Identifier: GPL-3.0-or-later

//! The paving edges' store on the simulation core (`RENDER-83`): which buildings' kerbs and stone
//! rows to plan again, their planning on the live site, roads and ground, and their rows by
//! 512 m chunk (the bay markings' store, `simulation::buildings::lot_rows`).
//!
//! A building is marked when its own site changes, when a site whose bounds touch its own
//! changes (its neighbour's paving, rule 1), when a road piece changes over its site (rule 2) and
//! when the ground changes under one of its pieces off its pad (a terrain stroke, an undo, a
//! road's or a site's graded reach); a load or a ground reset marks every building. A snapshot
//! plans up to `EDGE_SIDES_PER_SNAPSHOT` surface sides of marked buildings in parallel and
//! republishes the chunks whose rows changed. With them it reads the ground under the yard prop
//! parts of an authored lot (`MeshPart::yard`, `PARCEL-92`), for the building layer to stand them
//! on, and lays the lamps of the lit ones (`PARCEL-101`). Render data only: nothing reads it in the
//! simulation and nothing is saved. A lot's gravel mouths (`ROAD-148`, `edging::mouths`) are
//! rows of the same store, planned with its edges at the same marks.

use std::collections::HashMap;

use godot::prelude::Vector2;
use rayon::prelude::*;

use crate::assets::{AnchorType, SiteSurfaceEdge, SiteSurfaceMaterial};
use crate::nodes::sim::core::lot_fences::YARD_LAMP_BASE;
use crate::nodes::sim::core::state::SimCore;
use crate::nodes::sim::render::building_lod::spatial::yard_part_rise;
use crate::nodes::sim::render::buildings::building_part_pose;
use crate::simulation::buildings::allocator::edging::mouths::{
    self, MouthKind, MouthPiece, OuterSeam,
};
use crate::simulation::buildings::allocator::edging::{self, EdgeSite};
use crate::simulation::buildings::allocator::outline::{
    FLARE_REACH_M, OutlineRing, Standing, rounded_outline,
};
use crate::simulation::buildings::allocator::{
    Building, building_local_xz_pos, site_footprint_contains,
};
use crate::simulation::buildings::lot_rows::{BuiltRows, LotRows, RowsPublication};
use crate::simulation::core::handles::Handle;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::roadbed::{BandKind, PieceId};

// The surface sides of the marked buildings one snapshot plans at most (one building at least);
// the others wait, in id order, for the next snapshots, still drawn as they were.
const EDGE_SIDES_PER_SNAPSHOT: usize = 96;
/// The reach past a site's bounds for its neighbours' paving and walls, beyond the probe.
pub(super) const NEIGHBOUR_REACH_M: f32 = 0.1;
// The chords the road's surface follows a flare by, radians: a sixteenth of a right angle.
const FLARE_CHORD_RAD: f64 = std::f64::consts::FRAC_PI_2 / 16.0;
// How far inside a road's outer edge its band is read, metres: within the narrowest pavement.
const INSIDE_M: f64 = 0.05;
// How far a yard prop part may stand from its site's bounds, metres, for an edit of the ground
// under it to read it again (`MeshPart::yard`, `PARCEL-92`): the bounds hold the pad and the
// paving, not the bare ground of the lot. Farther out it is read at the site's next change.
const YARD_PART_REACH_M: f32 = 32.0;

/// The paving edges' store: the rows by chunk and, per building with pieces off its pad, the
/// bounds of those pieces, which a ground change there marks.
#[derive(Debug, Default)]
pub(crate) struct LotEdges {
    rows: LotRows,
    off_pad: HashMap<u64, [f32; 4]>,
}

impl LotEdges {
    /// The edges' half of a render snapshot. O(1).
    pub(crate) fn publication(&self) -> RowsPublication {
        self.rows.publication()
    }

    /// Whether any building waits to be planned again. O(1).
    pub(crate) fn has_dirty(&self) -> bool {
        self.rows.has_dirty()
    }

    /// The marked buildings, in id order (tests).
    #[cfg(test)]
    pub(crate) fn marked(&self) -> Vec<u64> {
        self.rows.marked()
    }
}

/// Grows a world XZ rectangle by `by` metres on every side.
pub(super) fn grown(rect: [f32; 4], by: f32) -> [f32; 4] {
    [rect[0] - by, rect[1] - by, rect[2] + by, rect[3] + by]
}

fn meets(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
}

// The 512 m chunk a building's rows publish in: its centre's.
fn building_chunk(building: &Building) -> (i32, i32) {
    let size = RegionGraph::CHUNK_SIZE;
    (
        (building.center_x / size).floor() as i32,
        (building.center_y / size).floor() as i32,
    )
}

impl SimCore {
    /// Marks just the site whose drawn outline changed.
    pub(super) fn mark_lot_edge_site(&mut self, handle: Handle<Building>) {
        self.lot_edges.rows.mark(handle.to_bits());
    }

    // The live buildings whose site bounds meet `rect`, by handle bits. O(sites in its cells).
    fn visit_sites_meeting(&self, rect: [f32; 4], mut visit: impl FnMut(usize, u64)) {
        self.allocator.site_cells.visit(rect, |index| {
            if index < self.allocator.buildings.len() {
                visit(
                    index,
                    self.allocator.building_handles.handle(index).to_bits(),
                );
            }
        });
    }

    /// Marks the edges of the buildings in `handles` (their sites were placed, rebuilt or
    /// removed) and of every site whose bounds touch one of `bounds`, the changed sites' old and
    /// new bounds (rule 1: a neighbour's paving came or went). O(changes x sites in their cells).
    pub(crate) fn mark_lot_edge_sites(
        &mut self,
        handles: &[Handle<Building>],
        bounds: impl IntoIterator<Item = [f32; 4]>,
    ) {
        let mut marked = Vec::new();
        for rect in bounds {
            self.visit_sites_meeting(grown(rect, NEIGHBOUR_REACH_M), |_, id| marked.push(id));
        }
        marked.extend(handles.iter().map(|handle| handle.to_bits()));
        for id in marked {
            self.lot_edges.rows.mark(id);
        }
    }

    /// Marks the edges of every site whose bounds meet one of `rects`, changed road pieces'
    /// bounds (rule 2: the road's seam moved over them). O(rectangles x sites in their cells).
    pub(crate) fn mark_lot_edge_roads(&mut self, rects: impl IntoIterator<Item = [f64; 4]>) {
        let mut marked = Vec::new();
        for rect in rects {
            let rect = grown(rect.map(|v| v as f32), NEIGHBOUR_REACH_M);
            self.visit_sites_meeting(rect, |_, id| marked.push(id));
        }
        for id in marked {
            self.lot_edges.rows.mark(id);
        }
    }

    /// Marks the edges of every building with a piece off its pad within `rect`, whose ground
    /// changed (world `[min_x, min_z, max_x, max_z]`). O(sites in the cells of `rect`, grown by
    /// `YARD_PART_REACH_M` while a building holds a yard prop part).
    pub(crate) fn mark_lot_edge_ground(&mut self, rect: [f32; 4]) {
        let mut marked = Vec::new();
        // no farther than the change itself while no building holds a yard prop part
        let held = !self.allocator.yard_part_ground.is_empty();
        let reach = if held { YARD_PART_REACH_M } else { 0.0 };
        self.visit_sites_meeting(grown(rect, reach), |_, id| {
            if self
                .lot_edges
                .off_pad
                .get(&id)
                .is_some_and(|b| meets(*b, rect))
            {
                marked.push(id);
            }
        });
        for id in marked {
            self.lot_edges.rows.mark(id);
        }
        // the fences of industrial plots stand on the same ground (round P13v)
        self.mark_lot_fence_ground(rect);
    }

    /// [`Self::mark_lot_edge_ground`] for each of `changed` grown by `reach`: the ground a road,
    /// site or base change can move. O(rectangles x sites in their cells).
    pub(crate) fn mark_lot_edge_ground_near(
        &mut self,
        changed: impl IntoIterator<Item = [f64; 4]>,
        reach: f64,
    ) {
        for [min_x, min_z, max_x, max_z] in changed {
            let ground = [min_x - reach, min_z - reach, max_x + reach, max_z + reach];
            self.mark_lot_edge_ground(ground.map(|v| v as f32));
        }
    }

    /// Marks every building's edges, planned at the next snapshot at once: a load, a ground
    /// reset. O(buildings log buildings).
    pub(crate) fn mark_all_lot_edges(&mut self) {
        let handles = &self.allocator.building_handles;
        let live = (0..self.allocator.buildings.len()).map(|i| handles.handle(i).to_bits());
        self.lot_edges.rows.mark_all(live);
        self.lot_fences.mark_all();
    }

    /// Plans the edges of the next marked buildings (a snapshot's share, `EDGE_SIDES_PER_SNAPSHOT`
    /// sides; every one after a load or a ground reset) in parallel and republishes their chunks.
    /// Waits while the site index is being rebuilt. O(the taken buildings' planning and pieces +
    /// their chunks' buildings); nothing when none is marked.
    pub(crate) fn build_lot_edges(&mut self) {
        // a finished building's lamps come on, a deserted one's go out
        while let Some(building) = self.allocator.yard_lamp_changes.pop() {
            self.lot_edges.rows.mark(building.to_bits());
        }
        if !self.lot_edges.has_dirty()
            || self.allocator.building_sites.len() != self.allocator.buildings.len()
        {
            return;
        }
        let allocator = &self.allocator;
        let sides = |id: u64| {
            let Some(index) = allocator.building_handles.resolve(Handle::from_bits(id)) else {
                return 1;
            };
            let site = &allocator.building_sites[index];
            site.surfaces.iter().map(|s| s.vertices_world.len()).sum()
        };
        let taken = self.lot_edges.rows.take(EDGE_SIDES_PER_SNAPSHOT, sides);
        let mut built = self.plan_lot_edges(taken);
        for ((id, _, _), off_pad) in &mut built {
            if let Some(under) = self.stand_yard_parts(*id) {
                *off_pad = Some(off_pad.map_or(under, |b| {
                    [b[0].min(under[0]), b[1].min(under[1]), b[2].max(under[2]), b[3].max(under[3])]
                }));
            }
        }
        for ((id, _, _), off_pad) in &built {
            match off_pad {
                Some(bounds) => self.lot_edges.off_pad.insert(*id, *bounds),
                None => self.lot_edges.off_pad.remove(id),
            };
        }
        self.lot_edges
            .rows
            .install(built.into_iter().map(|(rows, _)| rows).collect());
        #[cfg(all(test, debug_assertions))]
        self.check_lot_edges_are_fresh();
    }

    // Every building's edge rows are those a fresh plan gives, once none waits to be planned: a
    // change that reaches a building marks it (`RENDER-108`). The debug tests alone; O(buildings).
    #[cfg(all(test, debug_assertions))]
    fn check_lot_edges_are_fresh(&self) {
        self.check_outlines_are_fresh();
        if self.lot_edges.has_dirty() {
            return;
        }
        let handles = &self.allocator.building_handles;
        let live = (0..self.allocator.buildings.len()).map(|i| handles.handle(i).to_bits());
        for ((id, _, rows), _) in self.plan_lot_edges(live.collect()) {
            let held = self.lot_edges.rows.rows_of(id);
            let same = held.iter().map(|v| v.to_bits()).eq(rows.iter().map(|v| v.to_bits()));
            let building = handles.resolve(Handle::from_bits(id));
            assert!(
                same,
                "building {building:?} holds {} floats of edge rows that a fresh plan of {} does not give",
                held.len(),
                rows.len()
            );
        }
    }

    // Reads the ground under the yard prop parts of the building with handle bits `id` into the
    // allocator (a changed height asks the building layer to place them again), and gives their
    // pivots' bounds, `None` for a building without one. O(parts), one height read a yard part.
    fn stand_yard_parts(&mut self, id: u64) -> Option<[f32; 4]> {
        let allocator = &self.allocator;
        let pivots = (allocator.building_handles.resolve(Handle::from_bits(id)))
            .and_then(|index| {
                let building = &allocator.buildings[index];
                let manifest = &allocator.registry.get(&building.asset_id)?.manifest;
                let forward = manifest.building_frontage_forward();
                let yard = manifest.mesh_parts.iter().filter(|part| part.yard);
                let at = yard.map(|part| {
                    let p = part.local_transform().translation;
                    building_local_xz_pos(building, [p.x, 0.0, p.z], forward)
                });
                Some(at.collect::<Vec<_>>()).filter(|at| !at.is_empty())
            });
        let Some(pivots) = pivots else {
            self.allocator.yard_part_ground.remove(&id);
            self.lot_fences.set_lamps(id, (0, 0), Vec::new());
            return None;
        };
        let ground: Box<[f32]> = self.with_graded_surface(|surface, scratch| {
            (pivots.iter())
                .map(|p| surface.surface_height_at(f64::from(p.x), f64::from(p.y), scratch) as f32)
                .collect()
        });
        let allocator = &mut self.allocator;
        if allocator.yard_part_ground.get(&id) != Some(&ground) {
            allocator.yard_part_ground.insert(id, ground);
            // The pivots came from the building, so it stands.
            if let Some(index) = allocator.building_handles.resolve(Handle::from_bits(id)) {
                allocator.record_visual_change(index);
            }
        }
        let (chunk, rows) = self.yard_lamp_rows(id);
        self.lot_fences.set_lamps(id, chunk, rows);
        let first = [pivots[0].x, pivots[0].y, pivots[0].x, pivots[0].y];
        Some(pivots.iter().fold(first, |b, p| {
            [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)]
        }))
    }

    // The lamp rows of the building with handle bits `id` and their chunk: each lit yard prop part
    // at the pose the building layer draws it in (`lot_fences.rs`, `PARCEL-101`). None while the
    // building is built or once it is deserted: its lenses are dark. O(parts²), a lot's few.
    fn yard_lamp_rows(&self, id: u64) -> ((i32, i32), Vec<f32>) {
        let allocator = &self.allocator;
        let mut rows = Vec::new();
        let Some(index) = allocator.building_handles.resolve(Handle::from_bits(id)) else {
            return ((0, 0), rows);
        };
        let building = &allocator.buildings[index];
        let chunk = building_chunk(building);
        let entry = allocator.registry.get(&building.asset_id).filter(|_| {
            !(building.broken || building.is_deserted || building.is_under_construction())
        });
        let Some(entry) = entry else {
            return (chunk, rows);
        };
        for (at, part) in entry.manifest.mesh_parts.iter().enumerate() {
            let Some(lamp) = part.yard_lamp() else {
                continue;
            };
            let lamps = allocator.registry.yard_lamps();
            let Ok(code) = lamps.binary_search_by_key(&lamp.key(), |l| l.key()) else {
                continue;
            };
            let y = building.support_height_m + yard_part_rise(allocator, index, entry, at);
            let centre = Vector2::new(building.center_x, building.center_y);
            let pose = building_part_pose(centre, y, building.facing_dir, Some(entry), part);
            let ([x, _, z, t], s) = (pose.to_cols_array_2d(), part.scale.max(0.001));
            rows.extend_from_slice(&[
                x[0] / s, 0.0, z[0] / s, t[0], 0.0, 1.0, 0.0, t[1], x[2] / s, 0.0, z[2] / s, t[2],
                YARD_LAMP_BASE + code as f32, 0.0, 0.0, 0.0,
            ]);
        }
        (chunk, rows)
    }

    /// The planned rows of `buildings` and the bounds of their pieces off the pad, in parallel
    /// over them. O(their planning + one gather each + their pieces' height reads).
    pub(crate) fn plan_lot_edges(&self, buildings: Vec<u64>) -> Vec<(BuiltRows, Option<[f32; 4]>)> {
        crate::thread_pools::install(|| {
            buildings
                .into_par_iter()
                .map(|id| self.plan_building_edges(id))
                .collect()
        })
    }

    /// The planned stretches of the building with handle bits `id`, on its site as placed;
    /// nothing for a removed building or one without paving. O(planning, the module's bound).
    pub(crate) fn lot_edge_stretches(&self, id: u64) -> Vec<edging::EdgeStretch> {
        let Some(index) = self.allocator.building_handles.resolve(Handle::from_bits(id)) else {
            return Vec::new();
        };
        if self.allocator.building_sites[index].surfaces.is_empty() {
            return Vec::new();
        }
        self.with_lot_edge_site(index, edging::plan_edges)
    }

    /// Resolves the drawn rings from the live site's authored surfaces and local obstructions.
    /// The corner planner's bound, plus the candidates in the site's existing spatial cells.
    pub(super) fn plan_site_outline(&self, index: usize) -> Option<Vec<OutlineRing>> {
        let site = &self.allocator.building_sites[index];
        if site.surfaces.is_empty() {
            return None;
        }
        self.with_lot_edge_site(index, rounded_outline)
    }

    // The outline and the edges along it are planned from the same Driveways, entrance walk, things
    // standing on the paving, grounded road seams and neighbours within a flare's reach of the
    // site's bounds.
    fn with_lot_edge_site<T>(
        &self,
        index: usize,
        plan: impl FnOnce(&EdgeSite<'_>, Standing<'_>) -> T,
    ) -> T {
        let allocator = &self.allocator;
        let site = &allocator.building_sites[index];
        let building = &allocator.buildings[index];
        // The asset's surfaces carry the authored edge kinds (`PARCEL-13` round P13b).
        let parts = allocator.site_of(index);
        let home = parts.as_ref().is_some_and(|p| p.asset.manifest.is_home());
        let kinds: Vec<SiteSurfaceEdge> = site
            .surfaces
            .iter()
            .enumerate()
            .map(|(i, surface)| match surface.material {
                // whatever edge it has on a paved street (`RENDER-107`)
                SiteSurfaceMaterial::Gravel => SiteSurfaceEdge::None,
                material => edging::laid_edge(
                    (parts.as_ref().and_then(|p| p.surfaces.get(i)))
                        .map_or(material.default_edge(), |authored| authored.edge_kind()),
                    home,
                ),
            })
            .collect();
        let mut driveways = Vec::new();
        let mut on_paving = Vec::new();
        let mut entrance_walk = None;
        if let Some(parts) = &parts {
            let forward = parts.asset.manifest.building_frontage_forward();
            let world = |[x, z]: [f32; 2]| building_local_xz_pos(building, [x, 0.0, z], forward);
            driveways.extend(
                parts
                    .anchors
                    .iter()
                    .filter(|a| a.anchor_type == AnchorType::Driveway)
                    .filter_map(crate::assets::asset::validation::site_anchor_footprint)
                    .map(|corners| corners.map(world)),
            );
            on_paving.extend(parts.standing_on_paving().map(|corners| corners.map(world)));
            entrance_walk = parts.main_entrance().and_then(|door| {
                let door = building_local_xz_pos(building, door.position, forward);
                let facing = building.facing_dir.normalized();
                // The lot's front along the facing: an authored site's centred lot fronting +Z
                // by its z half (`docs/parcels.md` section 21.11); a generated site's recipe
                // rectangle (section 21.12).
                let cell_m = self.config.zone_cell_m;
                let center = Vector2::new(building.center_x, building.center_y);
                let lot_front = if parts.is_generated() {
                    parts.world_front(cell_m, center, facing).front
                } else {
                    center + facing * parts.lot(cell_m).half_size()[1]
                };
                let run = (lot_front - door).dot(facing);
                (run > 0.0).then(|| [door, door + facing * run])
            });
        }
        let (min_x, min_z, max_x, max_z) = site.bounds();
        let reach = grown([min_x, min_z, max_x, max_z], FLARE_REACH_M);
        let mut other_paving: Vec<&[Vector2]> = Vec::new();
        let mut walls: Vec<&[Vector2]> = site.yard_walls().collect();
        allocator.site_cells.visit(reach, |other| {
            if other == index || other >= allocator.building_sites.len() {
                return;
            }
            let neighbour = &allocator.building_sites[other];
            other_paving.extend(neighbour.surfaces.iter().map(|s| &s.vertices_world[..]));
            walls.extend(neighbour.yard_walls());
        });
        let roadbed = &self.transit_network.roadbed;
        let mut seams = Vec::new();
        let mut pieces = Vec::new();
        roadbed.for_each_grounded_seam_in_bounds(reach.map(f64::from), &mut pieces, |[a, b], _| {
            seams.push([a, b].map(|p| Vector2::new(p.x as f32, p.z as f32)));
        });
        let on_road = |p: Vector2| roadbed.grounded_height_at(p.x, p.y).is_some();
        plan(
            &EdgeSite {
                surfaces: &site.surfaces,
                kinds: &kinds,
                other_paving: &other_paving,
                walls: &walls,
                driveways: &driveways,
                entrance_walk,
                road_seams: &seams,
                on_road: &on_road,
            },
            Standing { on_paving: &on_paving, lot: Some(site.lot_footprint_world) },
        )
    }

    /// The road's own surface laid over its grass fringe where the paving of the building with
    /// handle bits `id` reaches it, on gravel roads (`ROAD-148`), sidewalks and walkways
    /// (`RENDER-106`; its walls there too); nothing for a removed building or one that reaches
    /// none. O(road pieces within reach), plus an O(1) band lookup a paved outer segment and the
    /// planning ([`mouths::plan_mouths`]) over the outer segments within reach.
    pub(crate) fn lot_mouths(&self, id: u64) -> Vec<MouthPiece> {
        let allocator = &self.allocator;
        let Some(index) = allocator.building_handles.resolve(Handle::from_bits(id)) else {
            return Vec::new();
        };
        let site = &allocator.building_sites[index];
        if site.surfaces.is_empty() && site.yard_walls().next().is_none() {
            return Vec::new();
        }
        let (min_x, min_z, max_x, max_z) = site.bounds();
        let reach = [min_x, min_z, max_x, max_z];
        let reach = grown(reach, FLARE_REACH_M + mouths::FADE_M).map(f64::from);
        let roadbed = &self.transit_network.roadbed;
        let mut pieces = Vec::new();
        roadbed.grounded_pieces_in_bounds(reach, &mut pieces);
        let graph = &self.region_graph;
        let mut seams = Vec::new();
        for piece in pieces {
            let gravel = match piece {
                PieceId::Span(edge) => graph.edge(edge).lies_level(),
                PieceId::Node(node) => graph.level_side_m(node).is_some(),
            };
            roadbed.for_each_piece_seam(piece, reach, |points, [from_m, to_m]| {
                // What lies just inside the edge: a side with no sidewalk has no grass to cover.
                let band = || {
                    let [a, b] = points;
                    let (dx, dz) = (b.x - a.x, b.z - a.z);
                    let inside = INSIDE_M / dx.hypot(dz).max(1.0e-6);
                    let (x, z) = ((a.x + b.x) * 0.5, (a.z + b.z) * 0.5);
                    roadbed.piece_band_at(piece, x - dz * inside, z + dx * inside)
                };
                let kind = match gravel {
                    true => MouthKind::Gravel,
                    false => match band() {
                        Some(BandKind::Sidewalk) => MouthKind::Sidewalk,
                        Some(BandKind::Footpath) => MouthKind::Walkway,
                        _ => return,
                    },
                };
                seams.push(OuterSeam {
                    kind,
                    points: points.map(|p| [p.x as f32, p.y as f32, p.z as f32]),
                    along: matches!(piece, PieceId::Span(_)).then_some(from_m < to_m),
                });
            });
        }
        // The paving as it is drawn, its flares fine enough for their run along the road to be
        // within a centimetre.
        let drawn: Vec<Vec<Vector2>> = match &site.outline {
            Some(rings) => rings.iter().map(|ring| ring.chords(FLARE_CHORD_RAD).collect()).collect(),
            None => site.surfaces.iter().map(|s| s.vertices_world.clone()).collect(),
        };
        mouths::plan_mouths(drawn.iter().map(|ring| &ring[..]), site.yard_walls(), &seams)
    }

    // One building's rows on the visible ground, and the bounds of its pieces off its pad. A
    // stretch deep on the pad stands at the pad's own height, read from no surface; the others
    // read the visible surface through one graded gather over their own points, none when every
    // stretch is deep on the pad.
    fn plan_building_edges(&self, id: u64) -> (BuiltRows, Option<[f32; 4]>) {
        let stretches = self.lot_edge_stretches(id);
        let mouths = self.lot_mouths(id);
        if stretches.is_empty() && mouths.is_empty() {
            return ((id, None, Vec::new()), None);
        }
        let allocator = &self.allocator;
        let index = allocator
            .building_handles
            .resolve(Handle::from_bits(id))
            .expect("a building with stretches or mouths is live");
        let site = &allocator.building_sites[index];
        let (pad, support) = (&site.footprint_world, site.support_height_m);
        let deep: Vec<bool> = stretches
            .iter()
            .map(|s| edging::deep_on_pad(s, pad))
            .collect();
        // A point on any pad keeps its height under a held terrain stroke (`TERRAIN-74`): the
        // building's own first, then its neighbours'.
        let on_pad = |[x, z]: [f32; 2]| {
            let p = Vector2::new(x, z);
            site_footprint_contains(pad, p) || allocator.any_site_hold_at(p)
        };
        let off = stretches.iter().zip(&deep).filter(|(_, deep)| !**deep);
        let mut rows = Vec::with_capacity((stretches.len() + mouths.len()) * edging::STRIDE);
        let off_pad = match edging::edge_gather_square(off.map(|(s, _)| s)) {
            None => edging::edge_rows(&stretches, |_, _, _| support, on_pad, &mut rows),
            Some(([x, z], reach)) => self.with_graded_surface(|surface, scratch| {
                surface.gather_near(x, z, reach, scratch);
                let height = |stretch: usize, x: f32, z: f32| {
                    if deep[stretch] {
                        support
                    } else {
                        surface.surface_height_near(f64::from(x), f64::from(z), scratch) as f32
                    }
                };
                edging::edge_rows(&stretches, height, on_pad, &mut rows)
            }),
        };
        mouths::mouth_rows(&mouths, &mut rows);
        let chunk = building_chunk(&self.allocator.buildings[index]);
        ((id, Some(chunk), rows), off_pad)
    }
}
