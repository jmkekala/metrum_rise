// SPDX-License-Identifier: GPL-3.0-or-later

//! Exact-input local topology/profile planning shared by preview and authoritative insertion.

use super::road_preview::RoadPreviewRequest;
use super::{RoadRejection, SimCore};
use crate::simulation::agriculture::{FieldClearanceIndex, PolygonFootprint};
use crate::simulation::buildings::allocator::{
    BuildingAllocator, ExplicitServicePlacementRejection,
};
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::road_edit::{
    PreparedRoadInput, RoadFrontages, RoadPreviewValidation, RoadProfile, RoadTopologyPlan,
    plan_road_edit,
};
use crate::simulation::network::roadbed::{PieceMesh, RoadbedSystem};
use crate::simulation::parcels::book::ParcelBook;
use crate::simulation::parcels::types::Point;
use crate::simulation::terrain::TerrainSystem;
use crate::simulation::zoning::{
    RoadContact, ZoningSystem,
    cells::{CellBounds, CellKey, CellMaps, CellStore},
    footprint_newly_covers, road_piece_newly_covers, road_piece_newly_meets,
};
use glam::DVec2;
use godot::prelude::{Vector2, Vector3};

/// Immutable preparation and solved local graph delta against pinned road/source revisions.
///
/// Retains resolved splits/connections, terminal extensions, junction-adjusted profiles and clips
/// when the edit's mutation frontier is complete. Readiness pins every dependency; commit
/// verifies the plan under the simulation lock before adopting it.
/// Exact request/revision matching is O(raw input points), identity checks O(local records).
#[derive(Debug)]
pub(crate) struct RoadEditPlan {
    request: RoadPreviewRequest,
    terrain_source_generation: u64,
    prepared: PreparedRoadInput,
    validation: RoadPreviewValidation,
    topology: Option<RoadTopologyPlan>,
}

/// A plotted reservation under a road edit's new pieces (`ZONE-09`, `ZONE-10`): it refuses the
/// stroke or the in-place edit, where zoned land is taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlottedOverlap {
    /// A committed farm field (`field_overlap`).
    Field,
    /// A mine's extraction area (`extraction_area_overlap`).
    ExtractionArea,
    /// The lot of an explicitly placed building, by index (`plotted_building_overlap`).
    Building(usize),
}

impl PlottedOverlap {
    /// The reason the commit reports for this overlap.
    pub(crate) fn reason(self) -> &'static str {
        match self {
            Self::Field => "field_overlap",
            Self::ExtractionArea => "extraction_area_overlap",
            Self::Building(_) => "plotted_building_overlap",
        }
    }

    /// The refusal of an explicit building whose lot holds this overlap (`ZONE-11`).
    pub(crate) fn placement_rejection(self) -> ExplicitServicePlacementRejection {
        match self {
            Self::Field => ExplicitServicePlacementRejection::FieldOverlap,
            Self::ExtractionArea => ExplicitServicePlacementRejection::ExtractionAreaOverlap,
            Self::Building(_) => ExplicitServicePlacementRejection::SiteOverlap,
        }
    }

    /// The refusal of a field (`field`) or an extraction area whose polygon holds this overlap
    /// (`ZONE-11`).
    pub(crate) fn work_area_refusal(self, field: bool) -> String {
        let (label, other) = if field {
            ("field", "a mine's extraction area")
        } else {
            ("extraction area", "another mine's extraction area")
        };
        match self {
            Self::Field if field => "field overlaps another field".to_owned(),
            Self::Field => format!("{label} overlaps a farm field"),
            Self::ExtractionArea => format!("{label} overlaps {other}"),
            Self::Building(_) => format!("{label} overlaps a placed building's lot"),
        }
    }

    /// The commit's report of this overlap; a building is named by its asset.
    pub(crate) fn rejection(self, core: &SimCore) -> RoadRejection {
        self.rejection_on(&CoreLand::of(core))
    }

    /// The report of this overlap against `land`, which names a building by its asset when it
    /// can ([`RoadLandSource::building_asset`]).
    pub(crate) fn rejection_on<S: RoadLandSource>(self, land: &S) -> RoadRejection {
        let detail = match self {
            Self::Field => "the road or its junctions overlap a farm field".to_owned(),
            Self::ExtractionArea => {
                "the road or its junctions overlap a mine's extraction area".to_owned()
            }
            Self::Building(index) => format!(
                "the road or its junctions overlap the lot of the placed building {}",
                land.building_asset(index).unwrap_or("?")
            ),
        };
        RoadRejection::new(self.reason(), detail)
    }
}

/// The land a [`RoadLandTake`] reads (`ZONE-09`): the live core at the commit
/// ([`CoreLand`]), the road tool's published view in the hover preview (round RZ3). The rules
/// are [`RoadLandTake::of`]'s alone; a source only answers lookups.
pub(crate) trait RoadLandSource {
    /// The cell store's maps.
    type Maps: CellMaps;
    /// How a building on a taken lot is named: its index in the live core, its stable handle in
    /// the view, whose indices a swap-remove may have renamed since it was published.
    type Building: Copy + Ord;
    /// Committed field reservations.
    fn fields(&self) -> &FieldClearanceIndex;
    /// Mines' extraction areas.
    fn extraction(&self) -> &FieldClearanceIndex;
    /// The zoning cells, painted and claimed.
    fn cells(&self) -> &CellStore<Self::Maps>;
    /// The lowest-index explicit site other than `ignore` (a building index) whose lot bounds
    /// meet `min`..`max` and whose lot passes `test`, as the allocator's
    /// [`crate::simulation::buildings::allocator::BuildingAllocator::first_explicit_site_lot`].
    fn first_explicit_site_lot(
        &self,
        min: Vector2,
        max: Vector2,
        ignore: Option<usize>,
        test: impl FnMut(&[Vector2; 4]) -> bool,
    ) -> Option<usize>;
    /// Visits the authored parcels (`ZONE-01`, no cell lot) whose bounds may meet `min`..`max`,
    /// each at least once, with their raw id and corners; nothing without authored parcels.
    fn visit_authored_parcels(
        &self,
        min: Vector2,
        max: Vector2,
        visit: impl FnMut(u64, &[Vector2; 4]),
    );
    /// The building standing on the parcel `lot`; `at` is a point inside the parcel.
    fn occupant(&self, lot: u64, at: DVec2) -> Option<Self::Building>;
    /// Whether `test` holds for one of the wall rectangles (world XZ corners) of the building
    /// standing on the parcel `lot`, `at` a point inside it; false without one (`ZONE-16`,
    /// rule 2).
    fn occupant_walls_meet(
        &self,
        lot: u64,
        at: DVec2,
        test: impl FnMut(&[[f64; 2]]) -> bool,
    ) -> bool;
    /// The asset of the building at `index` (an explicit site's), when the source holds the
    /// buildings: a refusal names it.
    fn building_asset(&self, _index: usize) -> Option<&str> {
        None
    }
    /// Visits the built parcels of the parcel book (`docs/parcels.md` section 19.2, `PARCEL-10`)
    /// whose bounding boxes meet `min`..`max`, each once, ascending by id, with its id, polygon
    /// (world millimetres, counter-clockwise) and the building standing on it.
    fn visit_built_parcels(
        &self,
        min: Vector2,
        max: Vector2,
        visit: impl FnMut(u64, &[Point], Option<Self::Building>),
    );
}

/// The live core as a [`RoadLandSource`]: the commit's land, read with the site query index
/// prepared (else every explicit site is a candidate). It borrows only the three parts of the
/// core it reads, so a [`super::RoadEditSite`] can hold it beside the core's graph.
#[derive(Clone, Copy)]
pub(crate) struct CoreLand<'a> {
    allocator: &'a BuildingAllocator,
    zoning: &'a ZoningSystem,
    // The parcel book, read for its built parcels (`PARCEL-10`); adopted, as every editor path
    // adopts it first.
    book: &'a ParcelBook,
    zone_cell_m: f32,
}

impl<'a> CoreLand<'a> {
    /// The land of `core`.
    pub(crate) fn of(core: &'a SimCore) -> Self {
        Self::from_parts(
            &core.allocator,
            &core.zoning,
            &core.parcels,
            core.config.zone_cell_m,
        )
    }

    /// The land of a core borrowed in parts.
    pub(crate) fn from_parts(
        allocator: &'a BuildingAllocator,
        zoning: &'a ZoningSystem,
        book: &'a ParcelBook,
        zone_cell_m: f32,
    ) -> Self {
        Self {
            allocator,
            zoning,
            book,
            zone_cell_m,
        }
    }
}

// Test builds count, on the calling thread, the built parcels the live core's take read from
// the book's cell index and those whose box met a cover's and were tested (bar R1-6).
#[cfg(test)]
thread_local! {
    pub(crate) static TAKE_READS: std::cell::Cell<[u64; 2]> = const { std::cell::Cell::new([0; 2]) };
}

/// The world-millimetre box `[least x, least z, greatest x, greatest z]` that holds the f32
/// box `min`..`max`. O(1).
pub(crate) fn box_mm(min: Vector2, max: Vector2) -> [i64; 4] {
    let down = |m: f32| (f64::from(m) * 1000.0).floor() as i64;
    let up = |m: f32| (f64::from(m) * 1000.0).ceil() as i64;
    [down(min.x), down(min.y), up(max.x), up(max.y)]
}

/// Whether the bounding box of `polygon` (world millimetres) meets the box `b`. O(vertices).
pub(crate) fn polygon_box_meets(polygon: &[Point], b: [i64; 4]) -> bool {
    let mut p = [i64::MAX, i64::MAX, i64::MIN, i64::MIN];
    for v in polygon {
        p = [p[0].min(v[0]), p[1].min(v[1]), p[2].max(v[0]), p[3].max(v[1])];
    }
    p[0] <= b[2] && b[0] <= p[2] && p[1] <= b[3] && b[1] <= p[3]
}

impl RoadLandSource for CoreLand<'_> {
    type Maps = crate::simulation::zoning::cells::LiveMaps;
    type Building = usize;

    fn fields(&self) -> &FieldClearanceIndex {
        &self.allocator.field_clearance
    }

    fn extraction(&self) -> &FieldClearanceIndex {
        &self.allocator.extraction_clearance
    }

    fn cells(&self) -> &CellStore {
        &self.zoning.cells
    }

    fn first_explicit_site_lot(
        &self,
        min: Vector2,
        max: Vector2,
        ignore: Option<usize>,
        test: impl FnMut(&[Vector2; 4]) -> bool,
    ) -> Option<usize> {
        self.allocator
            .first_explicit_site_lot(min, max, self.zone_cell_m, ignore, test)
    }

    fn visit_authored_parcels(
        &self,
        min: Vector2,
        max: Vector2,
        mut visit: impl FnMut(u64, &[Vector2; 4]),
    ) {
        let parcels = &self.zoning.parcels;
        if parcels.has_authored_parcels() {
            parcels.visit_in_bounds(min, max, |parcel| {
                if parcel.cell_lot().is_none() {
                    visit(parcel.id().raw(), &parcel.corners());
                }
            });
        }
    }

    fn occupant(&self, lot: u64, _at: DVec2) -> Option<usize> {
        self.zoning.parcel_by_raw_id(lot)?.occupied_building()
    }

    fn occupant_walls_meet(
        &self,
        lot: u64,
        _at: DVec2,
        test: impl FnMut(&[[f64; 2]]) -> bool,
    ) -> bool {
        let Some(parcel) = self.zoning.parcel_by_raw_id(lot) else {
            return false;
        };
        parcel
            .occupied_building()
            .and_then(|index| self.allocator.buildings.get(index))
            .is_some_and(|building| {
                self.allocator.any_wall_world(
                    &building.asset_id,
                    Vector2::new(building.center_x, building.center_y),
                    building.facing_dir,
                    Vector2::new(parcel.frontage_m(), parcel.depth_m()),
                    test,
                )
            })
    }

    fn building_asset(&self, index: usize) -> Option<&str> {
        self.allocator
            .buildings
            .get(index)
            .map(|building| building.asset_id.as_str())
    }

    // The book's cell index of built parcels (`BuiltParcels::in_box`): `O(c log n + k)` for the
    // `c` world cells the box touches and the `k` parcels found. Nothing without a built parcel.
    fn visit_built_parcels(
        &self,
        min: Vector2,
        max: Vector2,
        mut visit: impl FnMut(u64, &[Point], Option<usize>),
    ) {
        let built = self.book.built();
        if built.is_empty() {
            return;
        }
        let b = box_mm(min, max);
        let mut ids = Vec::new();
        built.in_box(self.book.world(), b, &mut ids);
        #[cfg(test)]
        TAKE_READS.with(|reads| reads.set([reads.get()[0] + ids.len() as u64, reads.get()[1]]));
        for id in ids {
            if let Some(record) = built.get(id)
                && polygon_box_meets(&record.polygon, b)
            {
                #[cfg(test)]
                TAKE_READS.with(|reads| reads.set([reads.get()[0], reads.get()[1] + 1]));
                let occupant = (self.allocator.parcel_buildings.get(&id))
                    .and_then(|&handle| self.allocator.building_handles.resolve(handle));
                visit(id, &record.polygon, occupant);
            }
        }
    }
}

/// The frontage band of a stretch of a live road (`PARCEL-57`): the stretch's centreline pieces,
/// each widened on either side to that side's outermost band edge (the roadbed profile's: the
/// curb chain a built parcel's street edges lie on, `docs/parcels.md` 19.25) and
/// [`BUILT_PARCEL_CONTACT_INSET_M`] beyond it. A built parcel fronts the stretch when its polygon
/// meets the band: the built parcels' counterpart of a cell lot's frontage interval
/// (`frontage_meets`).
pub(crate) struct FrontageBand {
    // Per piece: its start and unit direction in plan (x, z) and its length, world metres.
    pieces: Vec<(DVec2, DVec2, f64)>,
    // How far the band reaches from the centreline on the negative and the positive lateral side.
    reach: [f64; 2],
}

impl FrontageBand {
    /// The band of the stretch `stations_m` (physical metres from its start node, as the parcel
    /// store's `road_span_chunks` reads them) of `edge`. `O(edge segments)`.
    pub(crate) fn of(
        edge: &crate::simulation::network::graph::Edge,
        stations_m: [f32; 2],
    ) -> Self {
        let profile = crate::simulation::network::roadbed::RoadProfile::for_edge(edge);
        let reach = |positive| {
            f64::from(profile.side_half_widths_m(positive).1) + BUILT_PARCEL_CONTACT_INSET_M
        };
        let mut pieces = Vec::new();
        let mut station = 0.0;
        for points in edge.physical_geometry.windows(2) {
            if station > stations_m[1] {
                break;
            }
            let length = points[0].distance_to(points[1]);
            let start_s = station;
            station += length;
            if length <= 1e-6 || station < stations_m[0] {
                continue;
            }
            let at = |s: f32| {
                let p = points[0].lerp(points[1], ((s - start_s) / length).clamp(0.0, 1.0));
                DVec2::new(f64::from(p.x), f64::from(p.z))
            };
            let (a, b) = (at(stations_m[0]), at(stations_m[1]));
            let along = b - a;
            let length = along.length();
            if length > 0.0 {
                pieces.push((a, along / length, length));
            }
        }
        Self {
            pieces,
            reach: [reach(false), reach(true)],
        }
    }

    /// The world-millimetre box holding the band. `O(pieces)`.
    pub(crate) fn box_mm(&self) -> [i64; 4] {
        let pad = self.reach[0].max(self.reach[1]);
        let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        for &(a, t, length) in &self.pieces {
            for p in [a, a + t * length] {
                b = [
                    b[0].min(p.x - pad),
                    b[1].min(p.y - pad),
                    b[2].max(p.x + pad),
                    b[3].max(p.y + pad),
                ];
            }
        }
        [
            (b[0] * 1000.0).floor() as i64,
            (b[1] * 1000.0).floor() as i64,
            (b[2] * 1000.0).ceil() as i64,
            (b[3] * 1000.0).ceil() as i64,
        ]
    }

    /// Whether `polygon` (world millimetres) meets the band: one of its edges, clipped to a
    /// piece's length, crosses the centreline or comes within its side's reach. `O(pieces x
    /// vertices)`.
    pub(crate) fn meets(&self, polygon: &[Point]) -> bool {
        let metres = |p: &Point| DVec2::new(p[0] as f64, p[1] as f64) / 1000.0;
        self.pieces.iter().any(|&(a, t, length)| {
            let n = t.perp();
            (0..polygon.len()).any(|i| {
                let next = &polygon[(i + 1) % polygon.len()];
                let (p, q) = (metres(&polygon[i]) - a, metres(next) - a);
                let (up, uq, vp, vq) = (p.dot(t), q.dot(t), p.dot(n), q.dot(n));
                // the part of the edge beside the piece: `up + s (uq - up)` in `[0, length]`
                let (lo, hi) = if up == uq {
                    if !(0.0..=length).contains(&up) {
                        return false;
                    }
                    (0.0, 1.0)
                } else {
                    let (s0, s1) = (-up / (uq - up), (length - up) / (uq - up));
                    (s0.min(s1).max(0.0), s0.max(s1).min(1.0))
                };
                if lo > hi {
                    return false;
                }
                let (v0, v1) = (vp + lo * (vq - vp), vp + hi * (vq - vp));
                v0 * v1 <= 0.0 || v0.abs().min(v1.abs()) <= self.reach[usize::from(v0 > 0.0)]
            })
        })
    }
}

// The cell lots' answer (the parcel store's, `ROAD-118` round JS3), else the book's built parcels
// whose polygons meet the stretch's frontage band (`PARCEL-57`): every built parcel holds its
// building. The book is adopted, as every editor path adopts it first (`CoreLand`). `O(stretch
// segments + parcels in the stretch's chunks)` for the lots, then `O(c log n + k v s)` for the
// `c` world cells the band's box touches, the `k` built parcels found there, their `v` vertices
// and the band's `s` pieces; refused poses and commits only.
impl RoadFrontages for CoreLand<'_> {
    fn fronted(&self, graph: &RegionGraph, edge_idx: usize, stations_m: [f32; 2]) -> bool {
        if self.zoning.parcels.fronted(graph, edge_idx, stations_m) {
            return true;
        }
        let built = self.book.built();
        let Some(edge) = graph.get_edge(edge_idx).filter(|edge| !edge.deleted) else {
            return false;
        };
        if built.is_empty() {
            return false;
        }
        let band = FrontageBand::of(edge, stations_m);
        let b = band.box_mm();
        let mut ids = Vec::new();
        built.in_box(self.book.world(), b, &mut ids);
        ids.iter().any(|&id| {
            built.get(id).is_some_and(|record| {
                polygon_box_meets(&record.polygon, b) && band.meets(&record.polygon)
            })
        })
    }
}

/// What a road edit's new pieces take of the land under them (`ZONE-09`; the in-place edits,
/// `ZONE-10`): a plotted reservation refuses the edit; zoned land is taken, its lots removed with
/// the buildings on them and the paint of its covered cells erased. Only land the edit newly
/// covers counts: a field or extraction area when a new piece overlaps one and no replaced piece
/// overlapped any, a cell, lot or parcel when a new piece covers its road-contact interior and no
/// replaced piece did ([`road_piece_newly_covers`]). An edit may take land beyond its pieces by
/// the same rules, as extra footprints (a roundabout's island, decision D-ring:
/// [`footprint_newly_covers`]). A piece that meets a cell only inside its corner cuts takes the
/// lot on it when it newly meets the walls of the building standing there (`ZONE-16`, rule 2),
/// and nothing else. A plotted placement (`ZONE-11`) takes the land under its lot or
/// polygon by the same rules, as one footprint and no pieces ([`RoadLandTake::of_footprint`]).
/// `B` names the buildings as the source does ([`RoadLandSource::Building`]).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RoadLandTake<B = usize> {
    /// The first plotted reservation, pieces in order and each piece's field, then extraction
    /// area, then explicit site, then the extra footprints in order; the other fields are empty
    /// when it is set.
    pub(crate) plotted: Option<PlottedOverlap>,
    /// The reserved cells the pieces newly cover, sorted by key, with their paint (zero for an
    /// occupied lot's grace claim).
    pub(crate) cells: Vec<(CellKey, u16)>,
    /// The parcels the edit removes, raw ids ascending: the lots claiming those cells and the
    /// authored parcels (`ZONE-01`) the pieces newly cover (decision D1).
    pub(crate) lots: Vec<u64>,
    /// A point inside each of `lots`, in the same order: the road tool's view finds a parcel by
    /// its chunk.
    pub(crate) lot_points: Vec<DVec2>,
    /// The built parcels of the parcel book the edit newly covers, ids ascending
    /// (`PARCEL-10`): each goes with its building, and its land is released.
    pub(crate) built: Vec<u64>,
    /// The first vertex of each of `built`, world metres, in the same order: the road tool's
    /// view finds a built parcel by the world cell that holds it.
    pub(crate) built_points: Vec<DVec2>,
    /// The buildings standing on those parcels and built parcels, descending, the order in which
    /// their swap-removes leave the indices still to remove valid.
    pub(crate) buildings: Vec<B>,
}

impl<B> Default for RoadLandTake<B> {
    fn default() -> Self {
        Self {
            plotted: None,
            cells: Vec::new(),
            lots: Vec::new(),
            lot_points: Vec::new(),
            built: Vec::new(),
            built_points: Vec::new(),
            buildings: Vec::new(),
        }
    }
}

impl<B> RoadLandTake<B> {
    /// Whether the edit takes no zoned land: no cell, lot, parcel or built parcel.
    pub(crate) fn is_empty(&self) -> bool {
        self.cells.is_empty() && self.lots.is_empty() && self.built.is_empty()
    }
}

impl RoadLandTake {
    /// [`Self::of`] against the live core, as the commit takes it, with no extra footprint.
    pub(crate) fn in_core(core: &SimCore, pieces: &[&PieceMesh], before: &[&PieceMesh]) -> Self {
        Self::of(&CoreLand::of(core), pieces, before, &[], None)
    }

    /// [`Self::in_core`] of pieces whose plotted verdict a batch's dry run already gave on the
    /// same pieces and land (`ROAD-112` round F2): the zoned take alone, `plotted` `None`. A
    /// batch changes no plotted reservation (a stroke covering one refuses the batch), so the
    /// verdict holds; debug builds judge it again.
    pub(crate) fn in_core_judged(
        core: &SimCore,
        pieces: &[&PieceMesh],
        before: &[&PieceMesh],
    ) -> Self {
        let land = CoreLand::of(core);
        debug_assert!(
            first_plotted_overlap(&land, pieces, before).is_none(),
            "a batch stroke's dry run judged its pieces clear of plotted land"
        );
        Self::zoned(&land, pieces, before, &[])
    }
}

// What newly covers land in a take: a piece the edit installs, or an extra footprint.
#[derive(Clone, Copy)]
enum Cover<'a> {
    Piece(&'a PieceMesh),
    Footprint(&'a PolygonFootprint<'static>),
}

impl Cover<'_> {
    // World XZ bounds `[min_x, min_z, max_x, max_z]`.
    fn bounds_xz(self) -> [f64; 4] {
        match self {
            Self::Piece(mesh) => mesh.bounds_xz(),
            Self::Footprint(footprint) => {
                [footprint.min.x, footprint.min.y, footprint.max.x, footprint.max.y].map(f64::from)
            }
        }
    }

    // Whether it newly covers a four-cornered footprint under `contact`, `before` being the
    // replaced pieces.
    fn newly_covers(
        self,
        before: &[&PieceMesh],
        corners: &[DVec2; 4],
        contact: RoadContact,
    ) -> bool {
        match self {
            Self::Piece(mesh) => road_piece_newly_covers(mesh, before, corners, contact),
            Self::Footprint(footprint) => {
                footprint_newly_covers(footprint, before, corners, contact)
            }
        }
    }

    // Whether it overlaps a polygon of `index` (fields or extraction areas) other than the
    // owner's.
    fn overlaps(self, index: &FieldClearanceIndex, owner: Option<usize>) -> bool {
        match self {
            Self::Piece(mesh) => index.overlaps_road_piece(mesh),
            Self::Footprint(footprint) => index.overlaps(footprint, owner),
        }
    }

    // Whether it newly covers the polygon `interior` (a built parcel's contact interior,
    // [`built_parcel_contact_interior`]): it overlaps it with positive area and no piece in
    // `before` does. O(top triangles of the pieces in the polygon's bounds) or the overlay of
    // the footprint's and the polygon's vertices.
    fn newly_covers_polygon(self, before: &[&PieceMesh], interior: &[[f64; 2]]) -> bool {
        let polygon = PolygonFootprint::from_precise_slice(interior);
        let covers = match self {
            Self::Piece(mesh) => piece_covers(mesh, &polygon),
            Self::Footprint(footprint) => footprint.overlaps(&polygon),
        };
        covers && !before.iter().any(|old| piece_covers(old, &polygon))
    }

    // The f32 query box that contains these bounds.
    fn query_box(self) -> (Vector2, Vector2) {
        let [min_x, min_z, max_x, max_z] = self.bounds_xz();
        (
            outward(min_x, min_z, f32::next_down),
            outward(max_x, max_z, f32::next_up),
        )
    }
}

impl<B: Copy + Ord> RoadLandTake<B> {
    /// The take of `pieces`, the pieces the edit installs, and of `extra`, land it takes beyond
    /// them, over `before`, the pieces it replaces, against `land`: the fields, extraction areas
    /// and explicit sites, cells and parcels. `owner` is the building (an index) whose own
    /// field or extraction polygon and own lot the land may overlap: a farm's field or a mine's
    /// area (`ZONE-11`); `None` for road edits. O((pieces + extra) * reservations in their
    /// bounds * top triangles) plus a lookup per covered cell and lot; a piece with nothing
    /// reserved in its bounds costs one bounds query per index.
    pub(crate) fn of<S: RoadLandSource<Building = B>>(
        land: &S,
        pieces: &[&PieceMesh],
        before: &[&PieceMesh],
        extra: &[PolygonFootprint<'static>],
        owner: Option<usize>,
    ) -> Self {
        let covers = || {
            pieces
                .iter()
                .map(|&mesh| Cover::Piece(mesh))
                .chain(extra.iter().map(Cover::Footprint))
        };
        let plotted = Self::first_plotted(land, covers(), before, owner);
        if plotted.is_some() {
            return Self {
                plotted,
                ..Self::default()
            };
        }
        Self::zoned(land, pieces, before, extra)
    }

    // [`Self::of`] past its plotted verdict: the cells, lots and buildings the covers newly
    // cover.
    fn zoned<S: RoadLandSource<Building = B>>(
        land: &S,
        pieces: &[&PieceMesh],
        before: &[&PieceMesh],
        extra: &[PolygonFootprint<'static>],
    ) -> Self {
        let covers = || {
            pieces
                .iter()
                .map(|&mesh| Cover::Piece(mesh))
                .chain(extra.iter().map(Cover::Footprint))
        };
        let cells_store = land.cells();
        let mut cut_only = Vec::new();
        let mut keys = ZoningSystem::reserved_cells_newly_covered_by_road_pieces(
            cells_store,
            pieces,
            before,
            &mut cut_only,
        );
        if !extra.is_empty() && cells_store.has_reservations() {
            for cover in extra.iter().map(Cover::Footprint) {
                let [min_x, min_z, max_x, max_z] = cover.bounds_xz();
                let bounds = CellBounds {
                    min: DVec2::new(min_x, min_z),
                    max: DVec2::new(max_x, max_z),
                };
                cells_store.visit_reserved_footprints_in_bounds(bounds, |key, corners| {
                    if cover.newly_covers(before, &corners, RoadContact::Cell) {
                        keys.push(key);
                    }
                });
            }
            keys.sort_unstable();
            keys.dedup();
        }
        let mut lots = Vec::new();
        let cells = keys
            .into_iter()
            .map(|key| {
                if let Some(lot) = cells_store.lot(key).filter(|&lot| lot != 0)
                    && let Some(frame) = cells_store.frame(key.grid)
                {
                    lots.push((lot, centroid(&frame.corners(key.x, key.y))));
                }
                (key, cells_store.profile(key).unwrap_or(0))
            })
            .collect();
        for cover in covers() {
            let (min, max) = cover.query_box();
            land.visit_authored_parcels(min, max, |id, corners| {
                let corners = corners.map(|p| DVec2::new(f64::from(p.x), f64::from(p.y)));
                if cover.newly_covers(before, &corners, RoadContact::Plot) {
                    lots.push((id, centroid(&corners)));
                }
            });
        }
        // One point per lot, the first in cell order, so the products do not depend on the
        // order the pieces visit them in.
        lots.sort_by_key(|&(id, _)| id);
        lots.dedup_by_key(|&mut (id, _)| id);
        Self::take_lots_whose_walls_meet(land, pieces, before, cut_only, &mut lots);
        let built = Self::built_parcels_covered(land, covers(), before);
        let mut buildings: Vec<B> = lots
            .iter()
            .filter_map(|&(id, at)| land.occupant(id, at))
            .chain(built.iter().filter_map(|&(_, occupant, _)| occupant))
            .collect();
        let (built, built_points) = built.into_iter().map(|(id, _, at)| (id, at)).unzip();
        buildings.sort_unstable_by(|a, b| b.cmp(a));
        buildings.dedup();
        let (lots, lot_points) = lots.into_iter().unzip();
        Self {
            plotted: None,
            cells,
            lots,
            lot_points,
            built,
            built_points,
            buildings,
        }
    }

    // The built parcels of the parcel book the covers newly cover (`PARCEL-10`, the user's
    // decision of 2026-12-05: as a road edit meets a lot's building today), ids ascending with
    // their buildings: a
    // cover that overlaps a built parcel's contact interior with positive area where no piece
    // in `before` does. Found by the book's cell index of built parcels in each cover's bounds,
    // never by a scan of the city. O(covers * (cells in their bounds * log n + parcels found *
    // the cover's triangles in the parcel's bounds)).
    fn built_parcels_covered<'a, S: RoadLandSource<Building = B>>(
        land: &S,
        covers: impl Iterator<Item = Cover<'a>>,
        before: &[&PieceMesh],
    ) -> Vec<(u64, Option<B>, DVec2)> {
        let mut built = Vec::new();
        for cover in covers {
            let (min, max) = cover.query_box();
            land.visit_built_parcels(min, max, |id, polygon, occupant| {
                let interior = built_parcel_contact_interior(polygon);
                if cover.newly_covers_polygon(before, &interior) {
                    let at = DVec2::new(polygon[0][0] as f64, polygon[0][1] as f64) / 1000.0;
                    built.push((id, occupant, at));
                }
            });
        }
        built.sort_unstable_by_key(|&(id, ..)| id);
        built.dedup_by_key(|&mut (id, ..)| id);
        built
    }

    // Rule 2 of `ZONE-16`: of the cells a piece meets only inside their corner cuts, the lots
    // whose building's walls that piece newly meets, added to `lots` (sorted by id, the first
    // corner cell's centre as each one's point). O(corner cells * walls * the piece's triangles
    // in a wall's bounds); nothing without corner cells.
    fn take_lots_whose_walls_meet<S: RoadLandSource<Building = B>>(
        land: &S,
        pieces: &[&PieceMesh],
        before: &[&PieceMesh],
        mut cut_only: Vec<(CellKey, usize)>,
        lots: &mut Vec<(u64, DVec2)>,
    ) {
        if cut_only.is_empty() {
            return;
        }
        cut_only.sort_unstable();
        cut_only.dedup();
        let cells = land.cells();
        let mut walled = Vec::new();
        for (key, piece) in cut_only {
            let (Some(lot), Some(frame)) = (
                cells.lot(key).filter(|&lot| lot != 0),
                cells.frame(key.grid),
            ) else {
                continue;
            };
            if lots.binary_search_by_key(&lot, |&(id, _)| id).is_ok()
                || walled.iter().any(|&(id, _)| id == lot)
            {
                continue;
            }
            let at = centroid(&frame.corners(key.x, key.y));
            if land.occupant_walls_meet(lot, at, |wall| {
                road_piece_newly_meets(pieces[piece], before, wall)
            }) {
                walled.push((lot, at));
            }
        }
        lots.extend(walled);
        lots.sort_by_key(|&(id, _)| id);
    }

    /// The land a plotted placement takes (`ZONE-11`): [`Self::of`] of its lot or polygon
    /// `footprint` alone, replacing no piece, `owner` the building whose own polygon and lot it
    /// may overlap. O(reservations in the footprint's bounds * its vertices) plus a lookup per
    /// covered cell and lot.
    pub(crate) fn of_footprint<S: RoadLandSource<Building = B>>(
        land: &S,
        footprint: &PolygonFootprint<'static>,
        owner: Option<usize>,
    ) -> Self {
        Self::of(land, &[], &[], std::slice::from_ref(footprint), owner)
    }

    // The first plotted reservation a cover newly covers, covers in order; `owner`'s own
    // polygons and lot are not plotted for it.
    fn first_plotted<'a, S: RoadLandSource>(
        land: &S,
        mut covers: impl Iterator<Item = Cover<'a>>,
        before: &[&PieceMesh],
        owner: Option<usize>,
    ) -> Option<PlottedOverlap> {
        let (fields, extraction) = (land.fields(), land.extraction());
        let fields_before = before.iter().any(|mesh| fields.overlaps_road_piece(mesh));
        let extraction_before = before
            .iter()
            .any(|mesh| extraction.overlaps_road_piece(mesh));
        covers.find_map(|cover| {
            if !fields_before && cover.overlaps(fields, owner) {
                return Some(PlottedOverlap::Field);
            }
            if !extraction_before && cover.overlaps(extraction, owner) {
                return Some(PlottedOverlap::ExtractionArea);
            }
            let (min, max) = cover.query_box();
            land.first_explicit_site_lot(min, max, owner, |lot| {
                let corners = lot.map(|p| DVec2::new(f64::from(p.x), f64::from(p.y)));
                cover.newly_covers(before, &corners, RoadContact::Plot)
            })
            .map(PlottedOverlap::Building)
        })
    }
}

/// [`RoadLandTake::of`]'s plotted reservation only: the stroke's refusal, for the one-shot
/// checks (`ROAD-102`, decision D8).
pub(crate) fn first_plotted_overlap<S: RoadLandSource>(
    land: &S,
    pieces: &[&PieceMesh],
    before: &[&PieceMesh],
) -> Option<PlottedOverlap> {
    RoadLandTake::<S::Building>::first_plotted(
        land,
        pieces.iter().map(|&mesh| Cover::Piece(mesh)),
        before,
        None,
    )
}

// Whether a piece's top triangles overlap `polygon` with positive area; only a piece on the
// ground covers land (`ZONE-09`, decision D2), as the zoning take's own test of a piece reads it.
fn piece_covers(mesh: &PieceMesh, polygon: &PolygonFootprint) -> bool {
    if !mesh.grounded() {
        return false;
    }
    let bounds = [polygon.min.x, polygon.min.y, polygon.max.x, polygon.max.y].map(f64::from);
    mesh.any_top_triangle_in_bounds(bounds, |triangle| {
        let points = mesh
            .triangle_points(triangle)
            .map(|point| [point.x, point.z]);
        polygon.overlaps_precise_points(&points)
    })
}

/// How far a built parcel's contact interior lies inside its polygon, metres: a road that
/// enters the parcel by less takes nothing. A built parcel's street edges lie on the roadbed's
/// curb chain, rounded to the millimetre (`docs/parcels.md` section 3.3), and the pieces' top
/// triangles are `f32`; this keeps both roundings, a few millimetres at the world's far edge,
/// from reading as a cover (as `road_contact_interior` keeps a cell's).
pub(crate) const BUILT_PARCEL_CONTACT_INSET_M: f64 = 0.02;

/// A built parcel's contact interior: its polygon (world millimetres, counter-clockwise) moved
/// inward by [`BUILT_PARCEL_CONTACT_INSET_M`], each vertex along its corner's mitre, a mitre
/// capped at ten times the inset (a spike's tip is pulled back along its bisector), in world
/// metres. Repeated vertices are skipped. A concave polygon keeps its notches. O(vertices).
pub(crate) fn built_parcel_contact_interior(polygon: &[Point]) -> Vec<[f64; 2]> {
    let mut points: Vec<[f64; 2]> = Vec::with_capacity(polygon.len());
    for p in polygon {
        let q = [p[0] as f64 / 1000.0, p[1] as f64 / 1000.0];
        if points.last() != Some(&q) {
            points.push(q);
        }
    }
    while points.len() > 1 && points.first() == points.last() {
        points.pop();
    }
    let n = points.len();
    if n < 3 {
        return points;
    }
    let d = BUILT_PARCEL_CONTACT_INSET_M;
    let unit_left = |a: [f64; 2], b: [f64; 2]| {
        let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
        let len = dx.hypot(dz);
        [-dz / len, dx / len]
    };
    (0..n)
        .map(|i| {
            let (prev, at, next) = (points[(i + n - 1) % n], points[i], points[(i + 1) % n]);
            // the left of a counter-clockwise ring is its inside
            let (n1, n2) = (unit_left(prev, at), unit_left(at, next));
            let sum = [n1[0] + n2[0], n1[1] + n2[1]];
            let cos = n1[0] * n2[0] + n1[1] * n2[1];
            // the mitre `d (n1 + n2) / (1 + n1 . n2)`, of length `d / cos(half the turn)`
            let scale = if 1.0 + cos > 0.02 {
                (d / (1.0 + cos)).min(10.0 * d / sum[0].hypot(sum[1]).max(f64::EPSILON))
            } else {
                10.0 * d / sum[0].hypot(sum[1]).max(f64::EPSILON)
            };
            [at[0] + sum[0] * scale, at[1] + sum[1] * scale]
        })
        .collect()
}

// The mean of a quad's corners: a point inside a convex lot or cell.
fn centroid(corners: &[DVec2; 4]) -> DVec2 {
    corners.iter().copied().sum::<DVec2>() * 0.25
}

// A world point rounded to f32 away from a query box's interior by `step` (`next_down` for its
// minimum, `next_up` for its maximum), so the f32 box contains the f64 one.
fn outward(x: f64, z: f64, step: fn(f32) -> f32) -> Vector2 {
    Vector2::new(step(x as f32), step(z as f32))
}

impl RoadEditPlan {
    /// Builds the local road solution from borrowed live inputs without cloning the city.
    pub(crate) fn compile(core: &SimCore, request: RoadPreviewRequest) -> Self {
        Self::compile_from(
            &core.heightmap,
            &core.region_graph,
            &core.transit_network.roadbed,
            &CoreLand::of(core),
            request,
        )
    }

    /// Builds the local road solution from one generation's terrain, graph and roadbed: the
    /// live core's at commit, the road tool's context in a preview (`ROAD-68-E`), through the
    /// same preparation and validation, so the stroke reads no piece its edit rebuilds (`ROAD-68`
    /// open question 16). The request's profile (`ROAD-112` round H) decides the preparation;
    /// `frontages` (the live parcels, or the view's published land) guards stubs (`ROAD-118`).
    /// O(passes * (stroke points + local excerpt records)), one or two passes.
    pub(crate) fn compile_from(
        terrain: &TerrainSystem,
        graph: &RegionGraph,
        roadbed: &RoadbedSystem,
        frontages: &dyn RoadFrontages,
        request: RoadPreviewRequest,
    ) -> Self {
        let (prepared, validation, topology) = plan_road_edit(
            &request.points,
            request.fwd_lanes.clamp(0, 255) as u8,
            request.bkw_lanes.clamp(0, 255) as u8,
            (request.median, request.parking, request.attributes),
            terrain,
            graph,
            roadbed,
            frontages,
            request.snap_to_existing_roads,
            request.profile,
        );
        Self::new(
            request,
            terrain.source_generation(),
            prepared,
            validation,
            topology,
        )
    }

    /// This plan stamped with a later road-tool surface generation, for a batch stroke whose
    /// dry run planned it on exactly the graph, roadbed and terrain the commit now has
    /// (`ROAD-112` round F, [`super::road_batch::DryRunStroke::rebased`]). O(1).
    pub(crate) fn rebased_to(mut self, surface_generation: u64) -> Self {
        self.request.surface_generation = surface_generation;
        self
    }

    /// The stroke this plan was compiled for.
    pub(crate) fn request(&self) -> &RoadPreviewRequest {
        &self.request
    }

    /// The stroke's profile (`ROAD-112` round H), part of its request's identity.
    pub(crate) fn profile(&self) -> RoadProfile {
        self.request.profile
    }

    /// The prepared stroke.
    pub(crate) fn prepared(&self) -> &PreparedRoadInput {
        &self.prepared
    }

    /// Readiness against the live core. The local water query repeats under the commit lock, so
    /// a change in that independent system cannot authorize an obsolete result. Fields,
    /// extraction areas, plotted sites, parcels and painted cells are judged on the pieces the
    /// commit installs ([`RoadLandTake`], `ZONE-09`), which a plan alone does not have.
    pub(crate) fn status(&self, core: &SimCore) -> &'static str {
        if !self.validation.is_valid {
            return "invalid";
        }
        if self.topology.is_none() {
            return "provisional";
        }
        if self.request.surface_generation != core.road_tool_surface_generation
            || self.terrain_source_generation != core.heightmap.source_generation()
            || self.topology_for(&core.region_graph).is_none()
        {
            return "stale";
        }
        if !core.transit_network.roadbed.is_current() {
            return "pending";
        }
        if self.failed_check(core).is_some() {
            return "invalid";
        }
        "ready"
    }

    // The live-state check that refuses this road: water, the reason it names.
    fn failed_check(&self, core: &SimCore) -> Option<&'static str> {
        let fwd = self.request.fwd_lanes.clamp(0, 255) as u8;
        let bkw = self.request.bkw_lanes.clamp(0, 255) as u8;
        let validation = crate::nodes::sim::road_tool::validate_road_candidate_against_water(
            &self.prepared,
            fwd,
            bkw,
            &core.watermap,
            self.validation.clone(),
        );
        (!validation.is_valid).then_some(validation.invalid_reason)
    }

    /// Explains why this plan cannot be committed: the failed check when one failed, otherwise
    /// the plan's state (`road_plan_stale`, `road_plan_pending`, ...). Built only on refusal.
    pub(crate) fn rejection(&self, core: &SimCore) -> RoadRejection {
        let validation = &self.validation;
        let prepared = &self.prepared.points;
        if !validation.is_valid {
            return RoadRejection::from_validation(validation.invalid_reason, validation, prepared);
        }
        let status = self.status(core);
        if status == "invalid"
            && let Some(reason) = self.failed_check(core)
        {
            return RoadRejection::from_validation(reason, validation, prepared);
        }
        let (reason, detail) = match status {
            "stale" => (
                "road_plan_stale",
                "the road or terrain changed after the stroke was prepared",
            ),
            "pending" => (
                "road_plan_pending",
                "the roadbed was still being rebuilt for an earlier edit",
            ),
            "provisional" => (
                "road_plan_provisional",
                "the stroke's local road plan was incomplete",
            ),
            _ => (
                "road_plan_mismatch",
                "the prepared plan does not match the submitted stroke",
            ),
        };
        RoadRejection::new(reason, detail)
    }

    /// Retains the preparation and solved graph delta.
    pub(super) fn new(
        request: RoadPreviewRequest,
        terrain_source_generation: u64,
        prepared: PreparedRoadInput,
        validation: RoadPreviewValidation,
        topology: Option<RoadTopologyPlan>,
    ) -> Self {
        Self {
            request,
            terrain_source_generation,
            prepared,
            validation,
            topology,
        }
    }

    /// Borrows the solved input only for an exact click on unchanged road/terrain dependencies.
    pub(crate) fn prepared_input_for(
        &self,
        surface_generation: u64,
        terrain_source_generation: u64,
        raw_points: &[Vector3],
        fwd_lanes: i32,
        bkw_lanes: i32,
        snap_to_existing_roads: bool,
    ) -> Option<&PreparedRoadInput> {
        (self.validation.is_valid
            && self.request.surface_generation == surface_generation
            && self.terrain_source_generation == terrain_source_generation
            && self.request.fwd_lanes == fwd_lanes
            && self.request.bkw_lanes == bkw_lanes
            && self.request.snap_to_existing_roads == snap_to_existing_roads
            && self.request.points == raw_points)
            .then_some(&self.prepared)
    }

    /// Returns the plan's road validation after exact input/dependency matching.
    pub(crate) fn validation(&self) -> &RoadPreviewValidation {
        &self.validation
    }

    /// Borrows the solved local delta after exact request/revision matching by the caller.
    pub(crate) fn topology_for(&self, graph: &RegionGraph) -> Option<&RoadTopologyPlan> {
        self.topology
            .as_ref()
            .filter(|topology| topology.source_identities_match(graph))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::network::graph::RegionGraph;
    use crate::simulation::network::road_edit::prepare_road_input_for_tool;
    use crate::simulation::network::roadbed::RoadbedSystem;
    use crate::simulation::terrain::TerrainSystem;

    #[test]
    fn plan_requires_exact_raw_inputs_and_source_revisions() {
        let raw = vec![Vector3::ZERO, Vector3::new(24.0, 0.0, 0.0)];
        let prepared = prepare_road_input_for_tool(
            &raw,
            &TerrainSystem::new(65, 65),
            &RegionGraph::new(),
            &RoadbedSystem::new(16.0),
            true,
            crate::simulation::network::road_edit::RoadProfile::FollowGround,
            false,
        );
        let plan = RoadEditPlan::new(
            RoadPreviewRequest {
                surface_generation: 11,
                points: raw.clone(),
                fwd_lanes: 1,
                bkw_lanes: 1,
                snap_to_existing_roads: true,
                profile: RoadProfile::FollowGround,
                median: None,
                parking: crate::simulation::network::graph::RoadParking::NONE,
                attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
            },
            3,
            prepared,
            RoadPreviewValidation::valid(0.0),
            None,
        );
        assert!(plan.prepared_input_for(11, 3, &raw, 1, 1, true).is_some());
        assert!(plan.prepared_input_for(12, 3, &raw, 1, 1, true).is_none());
        assert!(plan.prepared_input_for(11, 4, &raw, 1, 1, true).is_none());
        assert!(plan.prepared_input_for(11, 3, &raw, 2, 1, true).is_none());
        assert!(plan.prepared_input_for(11, 3, &raw, 1, 2, true).is_none());
        assert!(plan.prepared_input_for(11, 3, &raw, 1, 1, false).is_none());
        let mut changed = raw.clone();
        changed[0].y += 0.01; // May prepare identically, but is still a different authored input.
        assert!(
            plan.prepared_input_for(11, 3, &changed, 1, 1, true)
                .is_none()
        );
        assert!(
            plan.prepared_input_for(11, 3, &plan.prepared.points, 1, 1, true)
                .is_none()
        );
    }
}
