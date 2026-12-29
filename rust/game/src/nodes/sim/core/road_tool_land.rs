// SPDX-License-Identifier: GPL-3.0-or-later

//! The land the road tool's hover preview takes (`ZONE-09`, round RZ3): the parcel book's built
//! parcels with their occupants, the explicit sites' lots, the field and extraction
//! reservations, published by the simulation thread when one of them changed, so the preview
//! judges a stroke's pieces with the commit's own rules ([`RoadLandTake::of`]) without the core.
//!
//! The built parcels (`PARCEL-10`) are held per 512 m world cell of the book
//! (`WorldFrame::cell_of`) and follow the book's cell revisions of built parcels
//! (`ParcelBook::built_cell_revisions`): a publication rebuilds only the cells whose built
//! parcels changed and shares the others. Occupants are named by their stable building handles,
//! which a swap-remove does not rename. The explicit sites are the allocator's snapshot, rebuilt
//! when the allocator's sites differ from it; the field and extraction indices are the
//! allocator's own `Arc`s.

use std::collections::HashMap;
use std::sync::Arc;

use glam::DVec2;
use godot::prelude::Vector2;

use super::road_edit_plan::{
    FrontageBand, RoadLandSource, RoadLandTake, box_mm, polygon_box_meets,
};
use super::state::SimCore;
use crate::simulation::agriculture::FieldClearanceIndex;
use crate::simulation::buildings::allocator::{ExplicitSiteSnapshot, RimEnd};
use crate::simulation::network::roadbed::PieceMesh;
use crate::simulation::network::turning_circles::EndedCircle;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::road_edit::RoadFrontages;
use crate::simulation::parcels::blocks::WorldFrame;
use crate::simulation::parcels::types::Point;

/// One built parcel of the parcel book as the road tool's land holds it (`PARCEL-10`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LandBuilt {
    /// Its id in the book.
    pub(crate) id: u64,
    /// Its polygon, world millimetres, counter-clockwise.
    pub(crate) polygon: Vec<Point>,
    // The occupant's building handle bits.
    occupant: Option<u64>,
    // The centre of the turning circle the occupant stands round (`ROAD-149`).
    rim: Option<Vector2>,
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

/// The road tool's land: the preview's [`RoadLandSource`].
pub(crate) struct ViewLand<'a> {
    /// The published land.
    pub(crate) land: &'a RoadToolLand,
}

impl ViewLand<'_> {
    /// The land the view's pieces take: [`RoadLandTake::of`] on this source. Buildings are
    /// named by their handles. With the buildings round the turning circles the stroke `ended` on
    /// the replica `graph`.
    pub(crate) fn take(
        &self,
        pieces: &[&PieceMesh],
        before: &[&PieceMesh],
        graph: &RegionGraph,
        ended: &[EndedCircle],
    ) -> RoadLandTake<u64> {
        RoadLandTake::of(self, pieces, before, &[], None).with_rims(self, graph, ended)
    }
}

impl RoadLandSource for ViewLand<'_> {
    type Building = u64;

    fn fields(&self) -> &FieldClearanceIndex {
        &self.land.fields
    }

    fn extraction(&self) -> &FieldClearanceIndex {
        &self.land.extraction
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

    // By the centre, which neither a split of the road nor a renumbered building changes.
    fn visit_rim_parcels(
        &self,
        _graph: &RegionGraph,
        ended: &EndedCircle,
        mut visit: impl FnMut(u64, &[Point], u64),
    ) {
        let reach = Vector2::new(ended.reach_m, ended.reach_m);
        self.land
            .visit_built_in(box_mm(ended.centre - reach, ended.centre + reach), |parcel| {
                if parcel.rim == Some(ended.centre)
                    && let Some(building) = parcel.occupant
                {
                    visit(parcel.id, &parcel.polygon, building);
                }
            });
    }
}

impl RoadFrontages for RoadToolLand {
    // The published built parcels whose polygons meet the stretch's frontage band, as the live
    // core answers it ([`super::road_edit_plan::CoreLand`]'s, `PARCEL-57`). `O(c + k log k + k v
    // s)` for the `c` world cells the band's box touches, the `k` built parcels found, their `v`
    // vertices and the band's `s` pieces; refused poses only.
    fn fronted(&self, graph: &RegionGraph, edge_idx: usize, stations_m: [f32; 2]) -> bool {
        let Some(edge) = graph.get_edge(edge_idx).filter(|edge| !edge.deleted) else {
            return false;
        };
        if self.built.is_empty() {
            return false;
        }
        let mut fronted = false;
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
    /// Unchanged: O(1). Otherwise O(explicit sites) when a building changed, the built parcels'
    /// changed cells ([`publish_built`]) and the `Arc` shares;
    /// never a prepare of the site query index (its rebuild order is the simulation's), so the
    /// sites wait for a frame that leaves it ready.
    pub(crate) fn refresh_road_tool_land(&mut self) -> Option<Arc<RoadToolLand>> {
        let state = &self.road_tool_publisher.land;
        let allocator = &self.allocator;
        let new_world = !state.published || state.world_epoch != self.world_epoch;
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
        if !(fields_changed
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
        if built_changed {
            publish_built(&mut land, book, allocator, &self.region_graph, new_world);
        }
        let state = &mut self.road_tool_publisher.land;
        if built_changed {
            state.built_revision = book.built_revision();
        }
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
    graph: &RegionGraph,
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
                    .and_then(|&handle| Some((handle, allocator.building_handles.resolve(handle)?)));
                let rim = occupant.and_then(|(_, index)| {
                    let building = allocator.buildings.get(index)?;
                    RimEnd::at(graph, building.edge_idx, building.frontage_t)
                });
                Some(LandBuilt {
                    id,
                    polygon: record.polygon.clone(),
                    occupant: occupant.map(|(handle, _)| handle.to_bits()),
                    rim: rim.map(|rim| rim.centre),
                })
            })
            .collect();
        // a cell left empty keeps its revision, so it is not read again until it changes
        land.built
            .insert(cell, Arc::new(BuiltChunk { revision, parcels }));
    }
}
