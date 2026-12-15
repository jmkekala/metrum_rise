// SPDX-License-Identifier: GPL-3.0-or-later

//! The land the road tool's hover preview takes (`ZONE-09`, round RZ3): the parcels with their
//! occupants, the explicit sites' lots, the field and extraction reservations, published by the
//! simulation thread when one of them changed, so the preview judges a stroke's pieces with the
//! commit's own rules ([`RoadLandTake::of`]) without the core.
//!
//! Parcels are held per 512 m parcel chunk and follow the parcel store's chunk revisions: a
//! publication rebuilds only the chunks whose revision moved and shares the others. Occupants are
//! named by their stable building handles, which a swap-remove does not rename. The explicit sites
//! are the allocator's snapshot, rebuilt when the allocator's sites differ from it; the field and
//! extraction indices are the allocator's own `Arc`s.
//!
//! The parcel book's built parcels (`PARCEL-10`) are held per 512 m world cell of the book
//! (`WorldFrame::cell_of`) and follow the book's cell revisions of built parcels
//! (`ParcelBook::built_cell_revisions`) the same way: a publication rebuilds only the cells whose
//! built parcels changed. Their occupants are named by handle too.

use std::collections::HashMap;
use std::sync::Arc;

use glam::DVec2;
use godot::prelude::Vector2;

use super::road_edit_plan::{
    FrontageBand, RoadLandSource, RoadLandTake, box_mm, polygon_box_meets,
};
use super::state::SimCore;
use crate::simulation::agriculture::FieldClearanceIndex;
use crate::simulation::buildings::allocator::ExplicitSiteSnapshot;
use crate::simulation::network::roadbed::PieceMesh;
use crate::simulation::zoning::cells::{CellStore, SharedMaps};
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::road_edit::RoadFrontages;
use crate::simulation::parcels::blocks::WorldFrame;
use crate::simulation::parcels::types::Point;
use crate::simulation::zoning::parcels::{self, ZoningParcel, chunk_key};

/// One parcel as the road tool's land holds it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct LandParcel {
    id: u64,
    corners: [Vector2; 4],
    aabb_min: Vector2,
    aabb_max: Vector2,
    // An authored parcel (`ZONE-01`): one without a cell lot.
    authored: bool,
    // The occupant's building handle bits.
    occupant: Option<u64>,
    // The road it fronts, its frontage centre as a share of the road's physical length and its
    // frontage width: the stub guard's facts (`ROAD-118` round JS3).
    frontage: (usize, f32, f32),
    // The occupant's wall rectangles (`ZONE-16`, rule 2), a range of its chunk's `walls`.
    walls: (u32, u32),
}

/// The parcels one parcel chunk lists, ascending by id, at the chunk's revision.
#[derive(Debug, Default)]
struct LandChunk {
    revision: u64,
    parcels: Vec<LandParcel>,
    // The occupants' walls as world XZ corners, in the order the parcels were read: rectangles,
    // or a corner asset's cut at its street corner (`ZONE-15`), with their corner count.
    walls: Vec<([[f64; 2]; 5], u8)>,
}

impl LandChunk {
    fn parcel(&self, id: u64) -> Option<&LandParcel> {
        let index = self
            .parcels
            .binary_search_by_key(&id, |parcel| parcel.id)
            .ok()?;
        Some(&self.parcels[index])
    }
}

/// One built parcel of the parcel book as the road tool's land holds it (`PARCEL-10`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LandBuilt {
    /// Its id in the book.
    pub(crate) id: u64,
    /// Its polygon, world millimetres, counter-clockwise.
    pub(crate) polygon: Vec<Point>,
    // The occupant's building handle bits.
    occupant: Option<u64>,
}

/// The built parcels whose boxes touch one world cell of the book, ascending by id, at the
/// cell's revision.
#[derive(Debug, Default)]
struct BuiltChunk {
    revision: u64,
    parcels: Vec<LandBuilt>,
}

/// The land a road-tool preview takes, as the simulation last published it.
#[derive(Clone, Debug, Default)]
pub(crate) struct RoadToolLand {
    // The publication's order: a slot keeps the newer of two lands published out of order.
    sequence: u64,
    chunks: HashMap<(i32, i32), Arc<LandChunk>>,
    authored: bool,
    fields: Arc<FieldClearanceIndex>,
    extraction: Arc<FieldClearanceIndex>,
    sites: Arc<ExplicitSiteSnapshot>,
    zone_cell_m: f32,
    // The parcel book's world, whose cells key `built`; `None` before the first publication.
    world: Option<WorldFrame>,
    built: HashMap<(i32, i32), Arc<BuiltChunk>>,
}

impl RoadToolLand {
    /// The publication's sequence number; a later publication's is greater.
    pub(crate) fn sequence(&self) -> u64 {
        self.sequence
    }

    /// The corners of the parcel `lot`, found by `at`, a point inside it.
    pub(crate) fn lot_corners(&self, lot: u64, at: DVec2) -> Option<[Vector2; 4]> {
        self.parcel(lot, at).map(|parcel| parcel.corners)
    }

    fn parcel(&self, lot: u64, at: DVec2) -> Option<&LandParcel> {
        self.chunk_parcel(lot, at).map(|(_, parcel)| parcel)
    }

    // The parcel `lot` with the chunk that holds it, found by `at`, a point inside it.
    fn chunk_parcel(&self, lot: u64, at: DVec2) -> Option<(&LandChunk, &LandParcel)> {
        let chunk = self
            .chunks
            .get(&chunk_key(Vector2::new(at.x as f32, at.y as f32)))?;
        Some((chunk, chunk.parcel(lot)?))
    }

    /// Visits the built parcels whose bounding boxes meet the world-millimetre box `b`, each
    /// once, ascending by id. `O(c + k log k)` for the `c` world cells the box touches and the
    /// `k` parcels they hold.
    pub(crate) fn visit_built_in(&self, b: [i64; 4], mut visit: impl FnMut(&LandBuilt)) {
        let Some(world) = self.world.as_ref().filter(|_| !self.built.is_empty()) else {
            return;
        };
        let (lo, hi) = (world.cell_of([b[0], b[1]]), world.cell_of([b[2], b[3]]));
        let mut found: Vec<&LandBuilt> = Vec::new();
        for i in lo.0..=hi.0 {
            for j in lo.1..=hi.1 {
                if let Some(chunk) = self.built.get(&(i, j)) {
                    found.extend(
                        (chunk.parcels.iter()).filter(|p| polygon_box_meets(&p.polygon, b)),
                    );
                }
            }
        }
        found.sort_unstable_by_key(|p| p.id);
        found.dedup_by_key(|p| p.id);
        found.into_iter().for_each(&mut visit);
    }

    /// The built parcel `id`, found by a point `at` (world metres) of its polygon's box: the
    /// demolition outline of a take's built parcel (`RoadLandTake::built_points`). `O(log k)`.
    pub(crate) fn built_parcel(&self, id: u64, at: DVec2) -> Option<&LandBuilt> {
        let world = self.world.as_ref()?;
        let at = [(at.x * 1000.0).round() as i64, (at.y * 1000.0).round() as i64];
        let chunk = self.built.get(&world.cell_of(at))?;
        let index = chunk.parcels.binary_search_by_key(&id, |p| p.id).ok()?;
        Some(&chunk.parcels[index])
    }
}

/// The road tool's land with the view's cells: the preview's [`RoadLandSource`].
pub(crate) struct ViewLand<'a> {
    /// The published land.
    pub(crate) land: &'a RoadToolLand,
    /// The view's copy of the cell store.
    pub(crate) cells: &'a CellStore<SharedMaps>,
}

impl ViewLand<'_> {
    /// The land the view's pieces take: [`RoadLandTake::of`] on this source. Buildings are
    /// named by their handles.
    pub(crate) fn take(&self, pieces: &[&PieceMesh], before: &[&PieceMesh]) -> RoadLandTake<u64> {
        RoadLandTake::of(self, pieces, before, &[], None)
    }
}

impl RoadLandSource for ViewLand<'_> {
    type Maps = SharedMaps;
    type Building = u64;

    fn fields(&self) -> &FieldClearanceIndex {
        &self.land.fields
    }

    fn extraction(&self) -> &FieldClearanceIndex {
        &self.land.extraction
    }

    fn cells(&self) -> &CellStore<SharedMaps> {
        self.cells
    }

    fn first_explicit_site_lot(
        &self,
        min: Vector2,
        max: Vector2,
        ignore: Option<usize>,
        test: impl FnMut(&[Vector2; 4]) -> bool,
    ) -> Option<usize> {
        self.land
            .sites
            .first_lot(min, max, self.land.zone_cell_m, ignore, test)
    }

    fn visit_authored_parcels(
        &self,
        min: Vector2,
        max: Vector2,
        mut visit: impl FnMut(u64, &[Vector2; 4]),
    ) {
        if !self.land.authored {
            return;
        }
        // A parcel listed in several chunks is visited once per chunk; the take deduplicates.
        for chunk in crate::simulation::zoning::parcels::chunks_for_aabb(min, max) {
            let Some(chunk) = self.land.chunks.get(&chunk) else {
                continue;
            };
            for parcel in chunk.parcels.iter().filter(|parcel| parcel.authored) {
                let (pmin, pmax) = (parcel.aabb_min, parcel.aabb_max);
                if pmin.x > max.x || pmin.y > max.y || pmax.x < min.x || pmax.y < min.y {
                    continue;
                }
                visit(parcel.id, &parcel.corners);
            }
        }
    }

    fn occupant(&self, lot: u64, at: DVec2) -> Option<u64> {
        self.land.parcel(lot, at)?.occupant
    }

    fn occupant_walls_meet(
        &self,
        lot: u64,
        at: DVec2,
        mut test: impl FnMut(&[[f64; 2]]) -> bool,
    ) -> bool {
        self.land
            .chunk_parcel(lot, at)
            .is_some_and(|(chunk, parcel)| {
                let (start, end) = parcel.walls;
                chunk.walls[start as usize..end as usize]
                    .iter()
                    .any(|(wall, len)| test(&wall[..usize::from(*len)]))
            })
    }

    fn visit_built_parcels(
        &self,
        min: Vector2,
        max: Vector2,
        mut visit: impl FnMut(u64, &[Point], Option<u64>),
    ) {
        self.land.visit_built_in(box_mm(min, max), |parcel| {
            visit(parcel.id, &parcel.polygon, parcel.occupant)
        });
    }
}

impl RoadFrontages for RoadToolLand {
    // The published parcels the stretch's chunks hold, as the parcel store answers it
    // ([`crate::simulation::zoning::parcels::ParcelStore`]'s `fronted`), else the published built
    // parcels whose polygons meet the stretch's frontage band, as the live core answers it
    // ([`super::road_edit_plan::CoreLand`]'s, `PARCEL-57`). `O(stretch segments + parcels in the
    // chunks)`, then `O(c + k log k + k v s)` for the `c` world cells the band's box touches, the
    // `k` built parcels found, their `v` vertices and the band's `s` pieces; refused poses only.
    fn fronted(&self, graph: &RegionGraph, edge_idx: usize, stations_m: [f32; 2]) -> bool {
        let Some(edge) = graph.get_edge(edge_idx).filter(|edge| !edge.deleted) else {
            return false;
        };
        let mut fronted = false;
        parcels::road_span_chunks(edge, stations_m, |chunk| {
            fronted = fronted
                || self.chunks.get(&chunk).is_some_and(|chunk| {
                    chunk.parcels.iter().any(|parcel| {
                        parcel.occupant.is_some()
                            && parcels::frontage_meets(
                                parcel.frontage,
                                edge_idx,
                                edge.physical_length,
                                stations_m,
                            )
                    })
                });
        });
        if fronted || self.built.is_empty() {
            return fronted;
        }
        let band = FrontageBand::of(edge, stations_m);
        self.visit_built_in(band.box_mm(), |parcel| {
            fronted = fronted || band.meets(&parcel.polygon);
        });
        fronted
    }
}

/// What the simulation last published of the land, and at which revisions.
#[derive(Default)]
pub(crate) struct RoadToolLandPublisher {
    land: Arc<RoadToolLand>,
    parcel_revision: u64,
    world_epoch: u64,
    building_revision: u64,
    // The parcel book's revision of built parcels the land holds (`ParcelBook::built_revision`).
    built_revision: u64,
    // False until the first publication, which takes everything.
    published: bool,
}

impl SimCore {
    /// The road tool's land when something in it changed since the last call, else `None`.
    /// Called at the end of every simulation frame; edits between frames are taken at the next.
    /// Unchanged: O(1). Otherwise O(parcel chunks) to find the changed ones plus O(parcels in
    /// the changed chunks), O(explicit sites) when a building changed, and the `Arc` shares;
    /// never a prepare of the site query index (its rebuild order is the simulation's), so the
    /// sites wait for a frame that leaves it ready.
    pub(crate) fn refresh_road_tool_land(&mut self) -> Option<Arc<RoadToolLand>> {
        let state = &self.road_tool_publisher.land;
        let parcels = &self.zoning.parcels;
        let allocator = &self.allocator;
        let new_world = !state.published || state.world_epoch != self.world_epoch;
        let parcels_changed = new_world || state.parcel_revision != parcels.overlay_revision();
        let fields_changed = !Arc::ptr_eq(&state.land.fields, &allocator.field_clearance);
        let extraction_changed =
            !Arc::ptr_eq(&state.land.extraction, &allocator.extraction_clearance);
        let sites_checked = (new_world
            || state.building_revision != allocator.building_ref_revision())
            && allocator.building_site_query_index_ready();
        let sites_changed =
            sites_checked && !allocator.explicit_site_snapshot_is_current(&state.land.sites);
        // The built parcels follow when the book is home (a commit's job holds them until the
        // next adoption, which a frame makes first).
        let book = &self.parcels;
        let built_changed = !book.in_job()
            && (new_world || state.built_revision != book.built_revision());
        let zone_cell_m = self.config.zone_cell_m;
        if !(parcels_changed
            || fields_changed
            || extraction_changed
            || sites_changed
            || built_changed
            || state.land.zone_cell_m != zone_cell_m)
        {
            if sites_checked {
                self.road_tool_publisher.land.building_revision = allocator.building_ref_revision();
            }
            return None;
        }
        let mut land = RoadToolLand::clone(&state.land);
        land.sequence += 1;
        land.zone_cell_m = zone_cell_m;
        land.fields = Arc::clone(&allocator.field_clearance);
        land.extraction = Arc::clone(&allocator.extraction_clearance);
        if sites_changed {
            land.sites = Arc::new(allocator.explicit_site_snapshot());
        }
        if parcels_changed {
            if new_world {
                land.chunks.clear();
            }
            // Chunks the store no longer lists (a cleared store) have no revision.
            land.chunks
                .retain(|&chunk, _| parcels.chunk_revision(chunk) != 0);
            let handles = &allocator.building_handles;
            for (chunk, revision) in parcels.chunk_revisions() {
                if land.chunks.get(&chunk).map(|held| held.revision) == Some(revision) {
                    continue;
                }
                let mut walls = Vec::new();
                let mut held: Vec<_> = parcels
                    .chunk_parcels(chunk)
                    .map(|parcel| land_parcel(parcel, handles, allocator, &mut walls))
                    .collect();
                held.sort_unstable_by_key(|parcel| parcel.id);
                land.chunks.insert(
                    chunk,
                    Arc::new(LandChunk {
                        revision,
                        parcels: held,
                        walls,
                    }),
                );
            }
            land.authored = parcels.has_authored_parcels();
        }
        if built_changed {
            publish_built(&mut land, book, allocator, new_world);
        }
        let state = &mut self.road_tool_publisher.land;
        if built_changed {
            state.built_revision = book.built_revision();
        }
        state.parcel_revision = parcels.overlay_revision();
        state.world_epoch = self.world_epoch;
        if sites_checked {
            state.building_revision = allocator.building_ref_revision();
        }
        state.published = true;
        state.land = Arc::new(land);
        Some(Arc::clone(&state.land))
    }
}

#[cfg(test)]
impl RoadToolLand {
    /// How many of this land's parcel chunks are `other`'s own (shared) and how many differ.
    pub(crate) fn shares_chunks_with(&self, other: &Self) -> (usize, usize) {
        self.chunks
            .iter()
            .fold((0, 0), |(shared, rebuilt), (key, chunk)| {
                if other
                    .chunks
                    .get(key)
                    .is_some_and(|held| Arc::ptr_eq(held, chunk))
                {
                    (shared + 1, rebuilt)
                } else {
                    (shared, rebuilt + 1)
                }
            })
    }
}

#[cfg(test)]
impl SimCore {
    /// The road tool's land as of now: refreshed, then the last published.
    pub(crate) fn current_road_tool_land(&mut self) -> Arc<RoadToolLand> {
        self.refresh_road_tool_land();
        Arc::clone(&self.road_tool_publisher.land.land)
    }
}

// The book's built parcels into `land` (`PARCEL-10`): the world cells whose revision moved since
// the land took them are read again (`BuiltParcels::in_box` on the cell's box), the others
// shared; every cell after a new world. `O(cells ever changed)` to find them plus `O(c log n +
// k)` for each changed cell's `k` parcels.
fn publish_built(
    land: &mut RoadToolLand,
    book: &crate::simulation::parcels::book::ParcelBook,
    allocator: &crate::simulation::buildings::allocator::BuildingAllocator,
    new_world: bool,
) {
    let world = *book.world();
    if new_world || land.world != Some(world) {
        land.built.clear();
        land.world = Some(world);
    }
    let built = book.built();
    let mut ids = Vec::new();
    for (cell, revision) in book.built_cell_revisions() {
        if land.built.get(&cell).map(|held| held.revision) == Some(revision) {
            continue;
        }
        let corner = world.cell_corner(cell);
        let far = crate::simulation::parcels::blocks::WORLD_CELL_MM - 1;
        built.in_box(&world, [corner[0], corner[1], corner[0] + far, corner[1] + far], &mut ids);
        let parcels: Vec<LandBuilt> = (ids.iter())
            .filter_map(|&id| {
                let record = built.get(id)?;
                let occupant = (allocator.parcel_buildings.get(&id))
                    .filter(|&&handle| allocator.building_handles.resolve(handle).is_some())
                    .map(|handle| handle.to_bits());
                Some(LandBuilt {
                    id,
                    polygon: record.polygon.clone(),
                    occupant,
                })
            })
            .collect();
        // a cell left empty keeps its revision, so it is not read again until it changes
        land.built
            .insert(cell, Arc::new(BuiltChunk { revision, parcels }));
    }
}

// One parcel as the land holds it; the occupant by its stable handle. A building without a
// handle yet (none is published so) keeps a name of its own: its index with the top bit set.
// The occupant's wall rectangles go to the end of `walls`. O(the occupant's mesh parts).
fn land_parcel(
    parcel: &ZoningParcel,
    handles: &crate::simulation::core::handles::HandleTable<
        crate::simulation::buildings::allocator::Building,
    >,
    allocator: &crate::simulation::buildings::allocator::BuildingAllocator,
    walls: &mut Vec<([[f64; 2]; 5], u8)>,
) -> LandParcel {
    let start = walls.len() as u32;
    if let Some(building) = parcel
        .occupied_building()
        .and_then(|index| allocator.buildings.get(index))
    {
        allocator.any_wall_world(
            &building.asset_id,
            Vector2::new(building.center_x, building.center_y),
            building.facing_dir,
            Vector2::new(parcel.frontage_m(), parcel.depth_m()),
            |wall| {
                let mut corners = [[0.0; 2]; 5];
                corners[..wall.len()].copy_from_slice(wall);
                walls.push((corners, wall.len() as u8));
                false
            },
        );
    }
    LandParcel {
        walls: (start, walls.len() as u32),
        id: parcel.id().raw(),
        corners: parcel.corners(),
        aabb_min: parcel.aabb_min(),
        aabb_max: parcel.aabb_max(),
        authored: parcel.cell_lot().is_none(),
        occupant: parcel.occupied_building().map(|index| {
            let handle = handles.handle(index);
            if handle.is_none() {
                (1 << 63) | index as u64
            } else {
                handle.to_bits()
            }
        }),
        frontage: (
            parcel.edge_idx(),
            parcel.frontage_center_t(),
            parcel.frontage_m(),
        ),
    }
}
