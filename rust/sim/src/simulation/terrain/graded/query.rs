// SPDX-License-Identifier: GPL-3.0-or-later

//! Point and ray queries of the graded surface (`TERRAIN-07`), for roads and building sites, the
//! read API the consumers moved to in `TERRAIN-07-F`. Every query evaluates the same pointwise
//! function as the bake and answers from the `GL0` lattice the surface renders with: a point
//! between lattice points lies on the `GL0` triangle under it, each lattice cell split along its
//! `(i, j)`-`(i + 1, j + 1)` diagonal.
//!
//! Exact pruning over the query's own window (`docs/terrain.md` T19 (a)): a query reads the
//! lattice points of a small rectangle (its `GL0` cell, one ring more for a normal, the cells
//! within a reach for the gather variant), and evaluates only the seams the bake's first pass
//! would list in a bin of that rectangle: those whose cone may bind its exact base range, and the
//! road seams within the band. Every other seam within the cap holds the base at every point of
//! the rectangle and is not a nearest seam, so it changes no value unless a cut's upper bound holds
//! a point below its base; such a point then takes the cones of the seams whose lower bound may
//! rise above its first-pass value (the bake's second pass, per point). The value is bitwise the
//! evaluation over every seam within the cap. Allocation-free once the scratch is warm.

use super::coverage::{
    covered_height_in, gather as gather_coverage, gather_from_pieces, mark_covered_cells,
};
use super::deck::DeckWindow;
use super::edge::{CROSSING_REACH_M, Hidden, NEIGHBOURS, hidden_value, may_cross};
use super::grade::{CAP_M, continues_ground, may_bind, may_lift};
use super::pad_walls::WalledSides;
use super::portal::PortalWindow;
use super::prune::box_distance;
use super::query_index::TerrainQueryIndex;
use super::sample::{BaseGrid, BaseWindow, Listed, NO_SEAM, Value, evaluate};
use super::seams::{Seam, road_seam};
use super::graded_sites::{FirstPass, NO_SITE, SiteBuffer, SiteSource};
use super::tile::{Level, TILE_M, TileKey, gl0_walled_marks, grown, meets};
#[cfg(debug_assertions)]
use super::query_index::GRADED_CHANGE_REACH_M;
#[cfg(debug_assertions)]
use crate::simulation::network::roadbed::PieceMesh;
#[cfg(debug_assertions)]
use std::sync::Arc;
use crate::assets::SiteSurfaceMaterial;
use crate::simulation::network::roadbed::{
    CoverageTriangle, GroundedPieceScratch, LocalSurfaceQuery, PieceId, RoadVec3, RoadbedSystem,
    WallSegment,
};
use crate::simulation::terrain::TerrainSystem;
use godot::prelude::Vector3;

// `GL0` lattice spacing, metres.
const GL0_M: f64 = 0.5;
// The tiles whose moved pad points (`TERRAIN-83`) a scratch keeps: a vehicle's contacts reach
// at most four.
const PAD_WALL_TILES: usize = 4;
// The `GL0` cells about a point within which a drawn triangle may hold it beside a walled pad
// side, and the lattice point after them (`pad_walls.rs` `REACH`).
const REACH_CELLS: i64 = 5;
// How near a site's pad or ramp must come to a point for a `GL0` lattice point beside it to
// move, metres, with margin: a marked point lies within a cell diagonal (0.71 m) of a pad seam,
// and `WalledSides::moves_near` reads points within two cells (1.42 m) of the point.
const PAD_WALL_NEAR_M: f64 = 4.0;
// Window growth beyond the cap: gathering more seams changes no value.
const WINDOW_PAD_M: f64 = 1.0;

/// What a point of the surface is, for consumers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GroundClass {
    /// Ungraded base terrain.
    Natural,
    /// Ground whose graded height differs from the base (`delta != 0`) outside footprints.
    Graded,
    /// Covered by a grounded road top triangle: the terrain is discarded there.
    Road,
    /// Inside a building site's support footprint (the allocator's predicate), paved or not:
    /// the terrain is the pad, at its support height.
    Pad,
    /// Outside every footprint, on a site surface (the frontage paving and aprons): the first
    /// surface holding the point, in canonical site order and authored order.
    Paved(SiteSurfaceMaterial),
}

/// Reused buffers of the queries, and what the last query or gather prepared.
#[derive(Default)]
pub struct QueryScratch {
    // The rectangle prepared: every lattice point the prepared queries read lies in it.
    rect: Option<[f64; 4]>,
    // Generation of the persistent inputs copied into this scratch.
    index_identity: u64,
    index_generation: u64,
    // The seams the first pass lists over `rect`: road seams in key order, unique, then the pad
    // seams in key order.
    window: Vec<Seam>,
    // The other seams whose box comes within the cap of `rect`, with their box's distance from
    // it: only a point below its base after the first pass reads them, so they are gathered
    // when the first such point needs them ([`GradedSurface::gather_rest`]).
    rest: Vec<(Seam, f64)>,
    // Whether `rest` holds the prepared rectangle's other seams.
    rest_ready: bool,
    // What `sites` and `rest` hold of the window's sites after an indexed preparation
    // (`TERRAIN-78` round R4): 0 the first pass's sites and none of their unlisted seams, 1 also
    // the sites whose seams may lift a first-pass value, with those sites' unlisted seams, 2
    // every site and every unlisted seam.
    site_rest: u8,
    // How many of `rest`'s seams are road seams: they come first.
    rest_roads: usize,
    // The prepared rectangle's exact base range, which sorted its seams.
    base_range: (f64, f64),
    base: BaseWindow,
    // Grounded pieces and top triangles gathered once for the prepared window's coverage reads.
    grounded: GroundedPieceScratch,
    /// Scratch of the road surface lookups.
    pub road_surface: LocalSurfaceQuery,
    coverage: Vec<[RoadVec3; 3]>,
    pieces: Vec<PieceId>,
    indexed_road_pieces: Vec<PieceId>,
    indexed_coverage_pieces: Vec<PieceId>,
    // The bridge deck pieces of the prepared window, from the index or the roadbed's cells.
    deck_pieces: Vec<PieceId>,
    // The bridge decks that may cap the base at the prepared points (`TERRAIN-90`).
    decks: DeckWindow,
    wall_segments: Vec<WallSegment>,
    walls: Vec<Seam>,
    sites: SiteBuffer,
    // The portal rows within the cap of `rect`, past which cones are hidden (`ROAD-61`).
    portals: PortalWindow,
    // The lattice deltas evaluated since the inputs above were last replaced.
    deltas: DeltaMemo,
    // Without a ready query index, the moved points of the last `GL0` tiles a point beside a
    // pad's edge read (`TERRAIN-83`), with the inputs they were found over (the delta memo's
    // stamp and the tile); the next entry to replace. Through an index, its entry keeps them.
    pad_walls: [Option<(u64, TileKey)>; PAD_WALL_TILES],
    walled: [WalledSides; PAD_WALL_TILES],
    pad_wall_next: usize,
    // Whether those moved points outlive a preparation ([`Self::hold_pad_walls`]).
    pad_walls_held: bool,
    // The edge rule's candidate seams of one hidden point (`TERRAIN-79`).
    edge_candidates: Vec<u32>,
    // The last tile the query index was asked about, with the index's identity and generation
    // then and its answer ([`GradedSurface::tile_is_quiet`]).
    quiet_tile: Option<((u64, u64, TileKey), Option<bool>)>,
    // Deterministically sampled gather-path comparison in debug and test builds.
    #[cfg(debug_assertions)]
    reference: Option<Box<QueryScratch>>,
    // In that comparison's own scratch, the moved pad points of its last tiles with everything
    // they were found from (`CODE-45`); `None` in every other scratch.
    #[cfg(debug_assertions)]
    reference_walls: Option<Box<ReferenceWalls>>,
    // In that comparison's own scratch, the rectangle its samples share one gather over while the
    // caller holds its surface ([`Self::hold_reference`]).
    #[cfg(debug_assertions)]
    held_reads: Option<[f64; 4]>,
    // Test reference: every gathered seam listed, as before the pruning.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) unpruned: bool,
    // Test counter: points whose value the second pass changed.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) lifts: std::cell::Cell<u32>,
    // Test counters of the indexed preparations' later site gathers: the lift gathers, the
    // sites they added to the first pass's, and the full gathers.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) site_gathers: std::cell::Cell<[u32; 3]>,
    // Test counter: the tiles whose moved pad points the scratch found itself (`PARCEL-52`).
    #[cfg(any(test, feature = "test-support"))]
    pad_wall_finds: std::cell::Cell<u32>,
}

impl QueryScratch {
    /// Keeps the moved pad points this scratch finds itself (`TERRAIN-83`: without a query
    /// index, or while the roadbed or the sites hold changes the index has not followed) from
    /// one preparation to the next, from this call until the next one, and forgets those kept
    /// before: for a reader whose queries in between all read the same unchanged terrain, roads
    /// and sites (a yard's resolve, which holds its surface while it reads its land block after
    /// block, `PARCEL-52`). Without it every preparation finds its tiles' points again, as the
    /// inputs may have changed between two queries. `O(1)`.
    pub(crate) fn hold_pad_walls(&mut self) {
        self.pad_walls = [None; PAD_WALL_TILES];
        self.pad_walls_held = true;
    }

    /// The debug comparison of the samples in `reads` gathers its inputs without the index once
    /// for all of them, at the first, from this call until [`Self::end_reference`] (`CODE-45`):
    /// for a reader that borrows one surface in between, so that nothing the gather reads can
    /// change. As many points are compared as without it. `O(1)`.
    #[cfg(debug_assertions)]
    pub(crate) fn hold_reference(&mut self, reads: [f64; 4]) {
        let reference = self.reference.get_or_insert_with(new_reference);
        // The drawing beside a pad's edge prepares `REACH_CELLS` round its point.
        reference.held_reads = Some(grown(reads, (REACH_CELLS + 1) as f64 * GL0_M));
        reference.rect = None;
        if let Some(walls) = &mut reference.reference_walls {
            walls.held = true;
            walls.kept.iter_mut().for_each(|kept| kept.read = false);
        }
    }

    /// Ends [`Self::hold_reference`]: every later sample gathers for itself again.
    #[cfg(debug_assertions)]
    pub(crate) fn end_reference(&mut self) {
        if let Some(reference) = &mut self.reference {
            reference.held_reads = None;
            reference.rect = None;
            if let Some(walls) = &mut reference.reference_walls {
                walls.held = false;
            }
        }
    }

    /// How many tiles' moved pad points the scratch found itself (a test counter).
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn pad_wall_finds(&self) -> u32 {
        self.pad_wall_finds.get()
    }
}

// The debug comparison's own scratch.
#[cfg(debug_assertions)]
fn new_reference() -> Box<QueryScratch> {
    Box::new(QueryScratch {
        reference_walls: Some(Box::default()),
        ..QueryScratch::default()
    })
}

// How many tiles' moved pad points the reference keeps: its samples, one point in 256, go round
// the tiles a run of queries reads.
#[cfg(debug_assertions)]
const REFERENCE_TILES: usize = 16;

// The moved pad points (`TERRAIN-83`) the debug reference found without the query index, a tile
// each, with the inputs they were found from. No counter of the index, the roadbed or the
// allocator says that they still hold, since the reference is there to catch an index that
// missed a change: every sample reads its tile's inputs again and compares them in full.
#[cfg(debug_assertions)]
#[derive(Default)]
struct ReferenceWalls {
    kept: Vec<KeptWalls>,
    next: usize,
    // whether the caller holds its surface ([`QueryScratch::hold_reference`]): then a tile whose
    // inputs were read since that began is not read again
    held: bool,
    // the inputs of the sample at hand, and the buffers they are read with
    now: WallInputs,
    pieces: Vec<PieceId>,
    sites: SiteBuffer,
}

#[cfg(debug_assertions)]
struct KeptWalls {
    inputs: WallInputs,
    walled: WalledSides,
    // whether the inputs were read, and equal, since the last hold began
    read: bool,
}

// Everything `gl0_walled_marks` reads: the tile and the terrain's lattice (no base height is
// read), the grounded road pieces within the reach a change moves a tile's answers from, as their
// published meshes (never written once published; held here, so an address stands for one mesh),
// and the sites there as the words a baked tile is adopted by.
#[cfg(debug_assertions)]
#[derive(Clone, Default)]
struct WallInputs {
    tile: Option<TileKey>,
    lattice: [u64; 3],
    roads: Vec<(PieceId, Arc<PieceMesh>)>,
    sites: Vec<u32>,
}

#[cfg(debug_assertions)]
impl PartialEq for WallInputs {
    fn eq(&self, other: &Self) -> bool {
        self.tile == other.tile
            && self.lattice == other.lattice
            && self.sites == other.sites
            && self.roads.len() == other.roads.len()
            && (self.roads.iter().zip(&other.roads))
                .all(|(a, b)| a.0 == b.0 && Arc::ptr_eq(&a.1, &b.1))
    }
}

#[cfg(debug_assertions)]
impl ReferenceWalls {
    // The moved pad points of `tile` on `surface`: those kept when the tile's inputs are equal in
    // full, else found from nothing. `O(pieces and sites in reach)`, and the find when they differ;
    // `O(1)` for a tile read before under the same hold.
    fn of(&mut self, surface: &GradedSurface<'_>, tile: TileKey) -> &WalledSides {
        let read = |kept: &KeptWalls| kept.read && kept.inputs.tile == Some(tile);
        if self.held && let Some(at) = self.kept.iter().position(read) {
            return &self.kept[at].walled;
        }
        let [x, z] = tile.origin();
        let reach = grown([x, z, x + TILE_M, z + TILE_M], GRADED_CHANGE_REACH_M);
        let grid = BaseGrid::of(surface.terrain);
        self.now.tile = Some(tile);
        self.now.lattice = [grid.half[0], grid.half[1], grid.cell_m].map(f64::to_bits);
        let (pieces, roads) = (&mut self.pieces, &mut self.now.roads);
        surface.roadbed.grounded_meshes_in_bounds(reach, pieces, roads);
        self.sites.gather_ordered(surface.sites, reach);
        self.sites.inputs(&mut self.now.sites);
        let at = match self.kept.iter().position(|kept| kept.inputs == self.now) {
            Some(at) => at,
            None => {
                let mut found = WalledSides::default();
                gl0_walled_marks(surface.terrain, surface.roadbed, surface.sites, tile, &mut found);
                let kept = KeptWalls {
                    inputs: self.now.clone(),
                    walled: found,
                    read: false,
                };
                // a tile whose inputs changed gives up its place, else the oldest
                let same = self.kept.iter().position(|k| k.inputs.tile == Some(tile));
                if same.is_none() && self.kept.len() < REFERENCE_TILES {
                    self.kept.push(kept);
                    self.kept.len() - 1
                } else {
                    let at = same.unwrap_or(self.next);
                    self.next = (at + 1) % REFERENCE_TILES;
                    self.kept[at] = kept;
                    at
                }
            }
        };
        self.kept[at].read = self.held;
        &self.kept[at].walled
    }
}

#[cfg(any(test, feature = "test-support"))]
impl QueryScratch {
    // The seams the last preparation listed, and those it gathered within the cap.
    #[cfg(test)]
    pub(super) fn listed(&mut self, surface: &GradedSurface<'_>) -> (usize, usize) {
        surface.gather_rest(self);
        (self.window.len(), self.window.len() + self.rest.len())
    }
}

/// The graded surface over a base heightmap, a roadbed and building sites: the read API every
/// consumer moves to. A point query walks the grounded chain segments and the sites within the
/// cap of its window (`O(P + V / 8)` for the pieces met and their runs of chain segments, plus
/// the sites of the 64 m site cells and the corners of the runs and sites that may bind), keeps
/// the `K` seams the pruning lists, `O(K log K)`, then costs `O(K)` per lattice point read (three
/// for a height, twelve for a normal), once a preparation however often the point is read, plus
/// `O(V)` once per window when a point a cut holds below its base needs the other seams. The
/// `_near` variants share one gather, and the lattice points they read, between the points within
/// a reach of a centre.
#[derive(Clone, Copy)]
pub struct GradedSurface<'a> {
    /// The base heightmap (its source samples).
    pub terrain: &'a TerrainSystem,
    /// The roadbed whose grounded outer chains and top triangles grade the terrain.
    pub roadbed: &'a RoadbedSystem,
    /// The building sites whose pads and surfaces grade and paint it; ready
    /// ([`SiteSource::ready`]) while the surface is queried.
    pub sites: &'a dyn SiteSource,
    /// Unsaved per-64 m candidate inputs. Production queries always provide it; isolated
    /// fixtures may omit it to exercise the gather reference.
    pub query_index: Option<&'a TerrainQueryIndex>,
}

impl GradedSurface<'_> {
    /// The authored base `b(p)`, metres.
    pub fn base_height_at(&self, x: f64, z: f64, scratch: &mut QueryScratch) -> f64 {
        // This fill is not a graded preparation. Do not let a later query reuse its rectangle's
        // seam state with these unrelated base samples.
        scratch.rect = None;
        scratch.deltas.forget();
        scratch.base.fill(self.terrain, [x, z, x, z]);
        scratch.base.at(x, z)
    }

    /// The graded ground the terrain renders: `GL0` values on the `GL0` triangle under the
    /// point; in a pad its support height. Under a road it is the hidden inside-rule surface,
    /// so callers test [`Self::mask_at`] first.
    pub fn ground_height_at(&self, x: f64, z: f64, scratch: &mut QueryScratch) -> f64 {
        let answer = self.ground_height_at_unchecked(x, z, scratch);
        self.debug_reference(x, z, answer, scratch, |surface, reference| {
            surface.ground_height_at_unchecked(x, z, reference)
        });
        answer
    }

    fn ground_height_at_unchecked(&self, x: f64, z: f64, scratch: &mut QueryScratch) -> f64 {
        let cell = Cell::at(x, z);
        self.prepare(cell.rect(0), scratch);
        if self.quiet(scratch) {
            let [tx, tz] = [x, z].map(|value| (value / TILE_M).floor() * TILE_M);
            self.prepare(grown([tx, tz, tx + TILE_M, tz + TILE_M], GL0_M), scratch);
            if self.quiet(scratch) {
                return scratch.base.at(x, z);
            }
        }
        self.ground_prepared(&cell, [x, z], scratch)
    }

    /// The visible surface: the road's height where a road on or above the ground covers the
    /// point, else the graded ground. A buried deck (a tunnel span, or a node piece where only
    /// tunnels meet) is never on it: no cone reaches past a portal row, so over a bore the
    /// surface is the hill (`ROAD-61`).
    pub fn surface_height_at(&self, x: f64, z: f64, scratch: &mut QueryScratch) -> f64 {
        match self.roadbed.exposed_height_at(x as f32, z as f32) {
            Some(height) => f64::from(height),
            None => self.ground_height_at(x, z, scratch),
        }
    }

    /// Visible height and rendered normal at one point, prepared as one graded query window; the
    /// road's as [`Self::surface_height_at`] takes it.
    pub fn surface_height_and_normal_at(
        &self,
        x: f64,
        z: f64,
        scratch: &mut QueryScratch,
    ) -> (f64, [f64; 3]) {
        if let Some((height, normal)) = self
            .roadbed
            .exposed_height_and_normal_at(x as f32, z as f32)
        {
            return (f64::from(height), normal.to_array().map(f64::from));
        }
        let cell = Cell::at(x, z);
        // A seam anywhere in a rendered tile switches that tile from its bilinear base mesh to
        // the GL0 lattice. Prepare the whole tile once so the height makes the same choice as
        // `surface_height_at`, with one GL0 ring for the centre normal's differences.
        let [tx, tz] = [x, z].map(|value| (value / TILE_M).floor() * TILE_M);
        self.prepare(grown([tx, tz, tx + TILE_M, tz + TILE_M], GL0_M), scratch);
        let height = if self.quiet(scratch) {
            scratch.base.at(x, z)
        } else {
            self.ground_prepared(&cell, [x, z], scratch)
        };
        (height, self.normal_prepared(&cell, scratch))
    }

    /// Visible height and rendered normal from the last [`Self::gather_near`]. The prepared
    /// window is retained for subsequent contact heights; a point outside it is prepared alone.
    pub fn surface_height_and_normal_near(
        &self,
        x: f64,
        z: f64,
        scratch: &mut QueryScratch,
    ) -> (f64, [f64; 3]) {
        if let Some((height, normal)) = self
            .roadbed
            .exposed_height_and_normal_at(x as f32, z as f32)
        {
            return (f64::from(height), normal.to_array().map(f64::from));
        }
        let cell = Cell::at(x, z);
        if !scratch.rect.is_some_and(|rect| holds(rect, cell.rect(1))) {
            let [tx, tz] = [x, z].map(|value| (value / TILE_M).floor() * TILE_M);
            self.prepare(grown([tx, tz, tx + TILE_M, tz + TILE_M], GL0_M), scratch);
        }
        let [tx, tz] = [x, z].map(|value| (value / TILE_M).floor() * TILE_M);
        let tile = grown([tx, tz, tx + TILE_M, tz + TILE_M], GL0_M);
        let height = if self.quiet_for(tile, x, z, scratch) {
            scratch.base.at(x, z)
        } else {
            self.ground_prepared(&cell, [x, z], scratch)
        };
        (height, self.normal_prepared(&cell, scratch))
    }

    /// Prepares the `_near` queries ([`Self::ground_height_near`], [`Self::surface_height_near`])
    /// for every point within `reach` metres of `(x, z)` on each axis: one gather for clustered
    /// points, such as a vehicle's contacts. The window is wider than one point's, so it lists
    /// more seams; every value stays exact.
    pub fn gather_near(&self, x: f64, z: f64, reach: f64, scratch: &mut QueryScratch) {
        // Production prepares exactly the contact cells and the centre normal's one-ring
        // stencil. The shared index carries each rendered tile's interpolation choice, so no
        // whole tile is needed. Index-free fixtures retain the gather reference's complete-tile
        // preparation, against which indexed queries are compared.
        let reach = reach.max(0.0);
        let first = Cell::at(x - reach, z - reach).rect(0);
        let last = Cell::at(x + reach, z + reach).rect(0);
        let centre = Cell::at(x, z).rect(1);
        let rect = [
            first[0].min(centre[0]),
            first[1].min(centre[1]),
            last[2].max(centre[2]),
            last[3].max(centre[3]),
        ];
        if !self.query_index.is_some_and(|index| index.ready_for(rect)) {
            let min_x = ((x - reach) / TILE_M).floor() * TILE_M;
            let min_z = ((z - reach) / TILE_M).floor() * TILE_M;
            let max_x = ((x + reach) / TILE_M).floor() * TILE_M + TILE_M;
            let max_z = ((z + reach) / TILE_M).floor() * TILE_M + TILE_M;
            self.prepare(grown([min_x, min_z, max_x, max_z], GL0_M), scratch);
            return;
        }
        self.prepare(rect, scratch);
    }

    /// [`Self::ground_height_at`] from the last [`Self::gather_near`], bitwise. A point whose
    /// cell lies outside the gathered window is prepared alone, so the answer is exact either way.
    pub fn ground_height_near(&self, x: f64, z: f64, scratch: &mut QueryScratch) -> f64 {
        let answer = self.ground_height_near_unchecked(x, z, scratch);
        self.debug_reference(x, z, answer, scratch, |surface, reference| {
            surface.ground_height_at_unchecked(x, z, reference)
        });
        answer
    }

    fn ground_height_near_unchecked(&self, x: f64, z: f64, scratch: &mut QueryScratch) -> f64 {
        let cell = Cell::at(x, z);
        if !scratch.rect.is_some_and(|rect| holds(rect, cell.rect(0))) {
            self.prepare(cell.rect(0), scratch);
        }
        let [tx, tz] = [x, z].map(|value| (value / TILE_M).floor() * TILE_M);
        let tile = grown([tx, tz, tx + TILE_M, tz + TILE_M], GL0_M);
        if self.quiet_for(tile, x, z, scratch) {
            return scratch.base.at(x, z);
        }
        self.ground_prepared(&cell, [x, z], scratch)
    }

    /// [`Self::ground_height_near`] at the `GL0` lattice point `(i, j)` (`(0.5 i, 0.5 j)` m),
    /// bitwise, for many lattice points read in runs (`ROAD-123`, the road tool's footprint hue).
    /// The point's 8 m block of the lattice is prepared once while the reads stay in it: one
    /// window through the shared query index, its coverage triangles raised over the block's
    /// points once, and each lattice point's rendered value evaluated at most once however many
    /// reads and triangle corners name it. A block costs `O(P + V / 8 + K log K)` for its window
    /// (as [`Self::gather_near`]), `O(T x R + H)` for its coverage (the `T` triangles meeting it,
    /// each over its `R <= 18` rows of the block, `O(log 18)` a row to its span, and the `H` points
    /// held), and `O(K)` a point read; a repeated read is `O(1)`. Without a ready index the read is [`Self::ground_height_near`]'s own.
    /// Allocation-free once the scratch is warm.
    pub fn ground_at_lattice(
        &self,
        [i, j]: [i64; 2],
        block: &mut LatticeBlock,
        scratch: &mut QueryScratch,
    ) -> f64 {
        // A block answers its cells' points, its last row and column included (so a 2 m cell's
        // points never straddle two blocks); a point outside it starts the block holding it.
        let held = block.origin.is_some_and(|origin| {
            (0..=BLOCK_CELLS).contains(&(i - origin[0]))
                && (0..=BLOCK_CELLS).contains(&(j - origin[1]))
        });
        if !held {
            self.prepare_block(LatticeBlock::origin_of([i, j]), block, scratch);
        }
        let origin = block.origin.expect("a prepared block");
        let (x, z) = (i as f64 * GL0_M, j as f64 * GL0_M);
        if !block.indexed {
            return self.ground_height_near(x, z, scratch);
        }
        let read = LatticeBlock::slot(origin, [i, j]);
        if !block.ground[read].is_nan() {
            return block.ground[read];
        }
        // Another query between two reads may have prepared the scratch elsewhere; preparing
        // the same rectangle again returns at once.
        self.prepare(block.rect, scratch);
        let answer = self.lattice_ground(x, z, block, scratch);
        block.ground[read] = answer;
        #[cfg(debug_assertions)]
        self.debug_reference(x, z, answer, scratch, |surface, reference| {
            surface.held_reference_at(x, z, reference)
        });
        answer
    }

    // The index-free answer at a point: from the one gather of the held rectangle where the caller
    // holds its surface and the point lies in it ([`QueryScratch::hold_reference`]), else from the
    // point's own. A wider rectangle only lists more seams; every value stays exact.
    #[cfg(debug_assertions)]
    fn held_reference_at(&self, x: f64, z: f64, reference: &mut QueryScratch) -> f64 {
        let cell = Cell::at(x, z).rect(REACH_CELLS);
        let Some(reads) = reference.held_reads.filter(|reads| holds(*reads, cell)) else {
            return self.ground_height_at_unchecked(x, z, reference);
        };
        if reference.rect != Some(reads) {
            self.prepare(reads, reference);
        }
        self.ground_height_near_unchecked(x, z, reference)
    }

    // [`Self::ground_height_near_unchecked`] at a lattice point of the prepared block, its
    // triangle's vertices from the block.
    fn lattice_ground(
        &self,
        x: f64,
        z: f64,
        block: &mut LatticeBlock,
        scratch: &mut QueryScratch,
    ) -> f64 {
        let [tx, tz] = [x, z].map(|value| (value / TILE_M).floor() * TILE_M);
        // The index answers per tile, so the block keeps its last tile's answer.
        let quiet = match block.quiet_tile {
            Some((tile, quiet)) if tile == [tx, tz] => quiet,
            _ => match self.query_index.and_then(|index| index.tile_is_quiet(x, z)) {
                Some(quiet) => {
                    block.quiet_tile = Some(([tx, tz], quiet));
                    quiet
                }
                None => {
                    let tile = grown([tx, tz, tx + TILE_M, tz + TILE_M], GL0_M);
                    self.quiet_for(tile, x, z, scratch)
                }
            },
        };
        if quiet {
            return scratch.base.at(x, z);
        }
        // The drawing beside a walled pad side, as `ground_height_near` answers it (`TERRAIN-83`).
        if let Some(drawn) = self.near_pad_wall([x, z], scratch) {
            return drawn;
        }
        let cell = Cell::at(x, z);
        let [w0, w1, w2] = cell.weights();
        let [v0, v1, v2] = cell.vertices();
        let first = self.block_vertex(v0, block, scratch);
        // At a lattice point the weights are `[1, 0, 0]`, and `1 v0 + 0 v1 + 0 v2` is `v0` bit
        // for bit: every vertex is finite (a base sample plus the `f32` delta of finite cones),
        // so the zero products are zeros, which leave `v0` as it is unless it is `-0.0` (a
        // `+0.0` product turns it positive). Only then are the other two vertices evaluated;
        // else a point evaluates its own vertex alone (`ROAD-123` round HF3).
        if [w0, w1, w2] == [1.0, 0.0, 0.0] && !(first == 0.0 && first.is_sign_negative()) {
            return first;
        }
        w0 * first
            + w1 * self.block_vertex(v1, block, scratch)
            + w2 * self.block_vertex(v2, block, scratch)
    }

    // [`Self::vertex`] of a point of the prepared block, its coverage from the block's raster;
    // evaluated once.
    fn block_vertex(
        &self,
        [i, j]: [i64; 2],
        block: &mut LatticeBlock,
        scratch: &mut QueryScratch,
    ) -> f64 {
        let origin = block.origin.expect("a prepared block");
        let slot = LatticeBlock::slot(origin, [i, j]);
        if block.vertex[slot].is_nan() {
            let (x, z) = (i as f64 * GL0_M, j as f64 * GL0_M);
            let road = (block.road[slot] > f32::NEG_INFINITY).then_some(block.road[slot]);
            let base = scratch.base.at(x, z);
            let delta = f64::from((self.evaluate(x, z, base, road, scratch) - base) as f32);
            block.vertex[slot] = base + delta;
        }
        block.vertex[slot]
    }

    // Prepares the block whose first lattice point is `origin`: the window of its points and the
    // next row and column (a lattice point's `GL0` triangle reads them), as
    // [`Self::ground_height_near`] would prepare a cell inside it, and the coverage raster
    // [`covered_height_in`] gives each point. Not indexed when the index is not ready for it.
    fn prepare_block(
        &self,
        origin: [i64; 2],
        block: &mut LatticeBlock,
        scratch: &mut QueryScratch,
    ) {
        let last = origin.map(|index| index + BLOCK_POINTS as i64 - 1);
        let rect = [
            origin[0] as f64 * GL0_M,
            origin[1] as f64 * GL0_M,
            last[0] as f64 * GL0_M,
            last[1] as f64 * GL0_M,
        ];
        block.origin = Some(origin);
        block.rect = rect;
        block.quiet_tile = None;
        block.vertex.fill(f64::NAN);
        block.ground.fill(f64::NAN);
        block.indexed = self.query_index.is_some_and(|index| index.ready_for(rect));
        if !block.indexed {
            return;
        }
        self.prepare(rect, scratch);
        // The raster: per point the highest holding triangle's height, `+ 0.0` as in
        // `covered_height_in`, whose maximum takes the same triangles in any order. Each
        // triangle scans only its span of each row ([`CoverageTriangle::for_each_held_in_row`],
        // bit for bit the predicate `covered_height_in` asks).
        block.road.fill(f32::NEG_INFINITY);
        let xs: [f64; BLOCK_POINTS] =
            std::array::from_fn(|k| (origin[0] + k as i64) as f64 * GL0_M);
        for triangle in &scratch.coverage {
            let Some(prepared) = CoverageTriangle::new(triangle) else {
                continue;
            };
            let (min_z, max_z) = triangle
                .iter()
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), p| {
                    (low.min(p.z), high.max(p.z))
                });
            let first = ((min_z / GL0_M).floor() as i64).max(origin[1]);
            for j in first..=((max_z / GL0_M).ceil() as i64).min(last[1]) {
                prepared.for_each_held_in_row(&xs, j as f64 * GL0_M, |k, height| {
                    let road =
                        &mut block.road[LatticeBlock::slot(origin, [origin[0] + k as i64, j])];
                    *road = road.max(height + 0.0);
                });
            }
        }
    }

    /// [`Self::mask_at`] from the last [`Self::gather_near`], equal to it; a point outside the
    /// gathered window is prepared alone.
    pub fn mask_near(&self, x: f64, z: f64, scratch: &mut QueryScratch) -> GroundClass {
        let answer = self.mask_near_unchecked(x, z, scratch);
        self.debug_reference(x, z, answer, scratch, |surface, reference| {
            surface.mask_at_unchecked(x, z, reference)
        });
        answer
    }

    /// Whether the local drainage section cuts the base here. Plants keep its banks clear.
    pub fn ditch_near(&self, x: f64, z: f64, scratch: &mut QueryScratch) -> bool {
        let point = [x, z, x, z];
        if !scratch.rect.is_some_and(|rect| holds(rect, point)) {
            self.prepare(point, scratch);
        }
        let drains = &scratch.decks.ditches;
        !drains.is_empty() && drains.bound_at(x, z) < scratch.base.at(x, z)
    }

    /// Whether an authored paving lies at the point, on a building's pad too, which
    /// [`Self::mask_near`] answers before its paving. From the last [`Self::gather_near`].
    pub fn paved_near(&self, x: f64, z: f64, scratch: &mut QueryScratch) -> bool {
        let point = [x, z, x, z];
        if !scratch.rect.is_some_and(|rect| holds(rect, point)) {
            self.prepare(point, scratch);
        }
        scratch.sites.material_at(x, z).is_some()
    }

    fn mask_near_unchecked(&self, x: f64, z: f64, scratch: &mut QueryScratch) -> GroundClass {
        let point = [x, z, x, z];
        if !scratch.rect.is_some_and(|rect| holds(rect, point)) {
            self.prepare(point, scratch);
        }
        if covered_height_in(&scratch.coverage, x, z).is_some() {
            return GroundClass::Road;
        }
        self.mask_prepared(x, z, scratch)
    }

    /// [`Self::surface_height_at`] from the last [`Self::gather_near`], bitwise.
    pub fn surface_height_near(&self, x: f64, z: f64, scratch: &mut QueryScratch) -> f64 {
        match self.roadbed.exposed_height_at(x as f32, z as f32) {
            Some(height) => f64::from(height),
            None => self.ground_height_near(x, z, scratch),
        }
    }

    /// What a parked car's contact stands on, from the last [`Self::gather_near`] (`PARK-05`):
    /// its own level, never a deck overhead. `level` is a structure bay's height, where the road
    /// piece nearest it answers; with none the car is on the ground, on the road there or the
    /// graded ground. Where nothing passes over a bay on the ground this is
    /// [`Self::surface_height_near`].
    pub fn parked_height_near(
        &self,
        x: f64,
        z: f64,
        level: Option<f32>,
        scratch: &mut QueryScratch,
    ) -> f64 {
        let (px, pz) = (x as f32, z as f32);
        let road = level.map_or_else(
            || self.roadbed.grounded_height_at(px, pz),
            |level| self.roadbed.height_nearest_at(px, pz, level),
        );
        road.map_or_else(|| self.ground_height_near(x, z, scratch), f64::from)
    }

    // The graded ground on the `GL0` triangle under the point of `cell`, from the prepared
    // window. Where the `GL0` bake moves a vertex of that triangle onto a walled pad side
    // (`TERRAIN-83`), the drawn triangle holding the point answers: the pad flat to its edge, the
    // bank from the wall's top.
    fn ground_prepared(&self, cell: &Cell, [x, z]: [f64; 2], scratch: &mut QueryScratch) -> f64 {
        if let Some(drawn) = self.near_pad_wall([x, z], scratch) {
            return drawn;
        }
        let [w0, w1, w2] = cell.weights();
        let [v0, v1, v2] = cell.vertices();
        w0 * self.vertex(v0, scratch)
            + w1 * self.vertex(v1, scratch)
            + w2 * self.vertex(v2, scratch)
    }

    // The drawn height where the `GL0` bake moves a lattice point within a cell of the point's
    // onto a walled pad side (`TERRAIN-83`), else `None`. First, where the prepared rectangle
    // holds the point and its window's sites were gathered whole, a point no site's pad or ramp
    // comes within `PAD_WALL_NEAR_M` of answers `None` in `O(sites in the window)`. Through a
    // ready query index, the tile's entry keeps its moved points, found once per entry
    // (`TerrainQueryIndex::tile_pad_walls`: an entry lives until a change within its reach
    // replaces it), so a tile without one answers `None` in `O(log tiles)`. Not while the
    // roadbed or the sites hold changes the index has not followed (a stroke's road follow
    // before its publication, a placement before its own): an entry may then predate a change
    // that will replace it. Otherwise (and without an index) a scratch keeps the moved points of
    // its last `PAD_WALL_TILES` tiles for the prepared window's inputs, found as the bake finds
    // them, on the calling thread (no pool).
    fn near_pad_wall(&self, [x, z]: [f64; 2], scratch: &mut QueryScratch) -> Option<f64> {
        if scratch.rect.is_some_and(|rect| holds(rect, [x, z, x, z]))
            && scratch.sites.is_complete()
            && !scratch.sites.seams_near(x, z, PAD_WALL_NEAR_M)
        {
            return None;
        }
        let tile = TileKey::at(x, z);
        #[cfg(debug_assertions)]
        if let Some(mut kept) = scratch.reference_walls.take() {
            let drawn = self.drawn_near(kept.of(self, tile), [x, z], scratch);
            scratch.reference_walls = Some(kept);
            return drawn;
        }
        let followed = !self.roadbed.terrain_changes_pending() && !self.sites.changes_pending();
        let indexed = self.query_index.filter(|_| followed).and_then(|index| {
            index.tile_pad_walls(x, z, |found| {
                gl0_walled_marks(self.terrain, self.roadbed, self.sites, tile, found);
            })
        });
        if let Some(walled) = indexed {
            return self.drawn_near(walled?, [x, z], scratch);
        }
        // A held scratch's points outlive the preparation ([`QueryScratch::hold_pad_walls`]):
        // no stamp is `u64::MAX`.
        let inputs = if scratch.pad_walls_held {
            u64::MAX
        } else {
            u64::from(scratch.deltas.stamp)
        };
        let key = (inputs, tile);
        let slot = match scratch.pad_walls.iter().position(|kept| *kept == Some(key)) {
            Some(slot) => slot,
            None => {
                let slot = scratch.pad_wall_next;
                scratch.pad_wall_next = (slot + 1) % PAD_WALL_TILES;
                let walled = &mut scratch.walled[slot];
                #[cfg(any(test, feature = "test-support"))]
                scratch.pad_wall_finds.set(scratch.pad_wall_finds.get() + 1);
                gl0_walled_marks(self.terrain, self.roadbed, self.sites, tile, walled);
                scratch.pad_walls[slot] = Some(key);
                slot
            }
        };
        let walled = std::mem::take(&mut scratch.walled[slot]);
        let drawn = self.drawn_near(&walled, [x, z], scratch);
        scratch.walled[slot] = walled;
        drawn
    }

    // [`Self::near_pad_wall`] from the moved points of the tile holding the point.
    fn drawn_near(
        &self,
        walled: &WalledSides,
        [x, z]: [f64; 2],
        scratch: &mut QueryScratch,
    ) -> Option<f64> {
        if !walled.moves_near(x, z) {
            return None;
        }
        // The drawn triangles about the point read lattice points four cells on: prepared
        // with them (a wider rectangle only lists more seams; every value stays exact).
        let cell = Cell::at(x, z);
        let reach = cell.rect(REACH_CELLS);
        if !scratch.rect.is_some_and(|rect| holds(rect, reach)) {
            self.prepare(reach, scratch);
        }
        let drawn = walled.drawn_at(x, z, |point| self.vertex(point, scratch));
        drawn?;
        // A point a pad or ramp holds (its edge included) answers its hold, as a lattice point
        // does: the drawn pad is flat to the seam, where the wall stands.
        let base = scratch.base.at(x, z);
        if scratch.sites.hold_at(x, z).is_some() && covered_height_in(&scratch.coverage, x, z).is_none() {
            return Some(base + f64::from((self.evaluate(x, z, base, None, scratch) - base) as f32));
        }
        drawn
    }

    /// The rendered `GL0` normal: per lattice point the central difference of the graded
    /// height over its four neighbours, interpolated over the `GL0` triangle under the point and
    /// normalized.
    pub fn normal_at(&self, x: f64, z: f64, scratch: &mut QueryScratch) -> [f64; 3] {
        let answer = self.normal_at_unchecked(x, z, scratch);
        self.debug_reference(
            x,
            z,
            answer.map(f64::to_bits),
            scratch,
            |surface, reference| {
                surface
                    .normal_at_unchecked(x, z, reference)
                    .map(f64::to_bits)
            },
        );
        answer
    }

    fn normal_at_unchecked(&self, x: f64, z: f64, scratch: &mut QueryScratch) -> [f64; 3] {
        let cell = Cell::at(x, z);
        self.prepare(cell.rect(1), scratch);
        self.normal_prepared(&cell, scratch)
    }

    fn normal_prepared(&self, cell: &Cell, scratch: &mut QueryScratch) -> [f64; 3] {
        let cell_m = scratch.base.grid().cell_m;
        let mut normal = [0.0; 3];
        for (weight, [i, j]) in cell.weights().into_iter().zip(cell.vertices()) {
            let (px, pz) = (i as f64 * GL0_M, j as f64 * GL0_M);
            let base = &scratch.base;
            let base_dx = (base.at(px + cell_m, pz) - base.at(px - cell_m, pz)) / (2.0 * cell_m);
            let base_dz = (base.at(px, pz + cell_m) - base.at(px, pz - cell_m)) / (2.0 * cell_m);
            let dx = base_dx
                + (self.delta([i + 1, j], scratch) - self.delta([i - 1, j], scratch))
                    / (2.0 * GL0_M);
            let dz = base_dz
                + (self.delta([i, j + 1], scratch) - self.delta([i, j - 1], scratch))
                    / (2.0 * GL0_M);
            let vertex = normalized([-dx, 1.0, -dz]);
            for axis in 0..3 {
                normal[axis] += weight * vertex[axis];
            }
        }
        normalized(normal)
    }

    /// What the point is, in this order: road where a grounded road top triangle covers it, pad
    /// inside a site's support footprint, paved on an authored site surface, graded where the
    /// graded value differs from the base, else natural.
    pub fn mask_at(&self, x: f64, z: f64, scratch: &mut QueryScratch) -> GroundClass {
        let answer = self.mask_at_unchecked(x, z, scratch);
        self.debug_reference(x, z, answer, scratch, |surface, reference| {
            surface.mask_at_unchecked(x, z, reference)
        });
        answer
    }

    fn mask_at_unchecked(&self, x: f64, z: f64, scratch: &mut QueryScratch) -> GroundClass {
        self.prepare([x, z, x, z], scratch);
        if covered_height_in(&scratch.coverage, x, z).is_some() {
            return GroundClass::Road;
        }
        self.mask_prepared(x, z, scratch)
    }

    #[cfg(debug_assertions)]
    fn debug_reference<T: std::fmt::Debug + PartialEq>(
        &self,
        x: f64,
        z: f64,
        answer: T,
        scratch: &mut QueryScratch,
        query: impl FnOnce(&GradedSurface<'_>, &mut QueryScratch) -> T,
    ) {
        let sample = x.to_bits().wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ z.to_bits().rotate_left(23);
        if self.query_index.is_none() || sample & 0xff != 0 {
            return;
        }
        let mut reference = scratch.reference.take().unwrap_or_else(new_reference);
        let surface = GradedSurface {
            terrain: self.terrain,
            roadbed: self.roadbed,
            sites: self.sites,
            query_index: None,
        };
        let expected = query(&surface, &mut reference);
        scratch.reference = Some(reference);
        assert_eq!(
            answer, expected,
            "indexed graded query differs at ({x}, {z})"
        );
    }

    #[cfg(not(debug_assertions))]
    fn debug_reference<T>(
        &self,
        _: f64,
        _: f64,
        _: T,
        _: &mut QueryScratch,
        _: impl FnOnce(&GradedSurface<'_>, &mut QueryScratch) -> T,
    ) {
    }

    /// The area form of [`Self::mask_at`]'s `Road` (by coverage) and `Pad` classes, for water's
    /// cells (`docs/terrain.md` T32 (a)): `out[j * (xs.len() - 1) + i]` is whether a grounded
    /// road top triangle or a building site's support footprint meets the closed cell
    /// `[xs[i], xs[i + 1]] x [zs[j], zs[j + 1]]` (`xs`, `zs` sorted). Exact: the coverage
    /// predicate's closed triangles, each footprint's closed polygon, exact orientations. Portal
    /// openings are not counted, and a footprint is not grown by the allocator predicate's 1 mm
    /// tolerance. The site index must be ready. `O(T + S + C)` for the triangles and sites met
    /// and the cells in their boxes.
    pub fn mark_cells_met_by_roads_and_pads(
        &self,
        xs: &[f64],
        zs: &[f64],
        out: &mut Vec<bool>,
        scratch: &mut QueryScratch,
    ) {
        out.clear();
        let (Some(&min_x), Some(&max_x), Some(&min_z), Some(&max_z)) =
            (xs.first(), xs.last(), zs.first(), zs.last())
        else {
            return;
        };
        out.resize(
            xs.len().saturating_sub(1) * zs.len().saturating_sub(1),
            false,
        );
        mark_covered_cells(self.roadbed, xs, zs, &mut scratch.pieces, out);
        // The gather replaces the window's sites, so no window stays prepared.
        scratch.rect = None;
        scratch.deltas.forget();
        scratch
            .sites
            .gather_unordered(self.sites, [min_x, min_z, max_x, max_z]);
        scratch.sites.mark_footprint_cells(xs, zs, out);
    }

    // [`Self::mask_at`] at an uncovered point of the prepared window.
    fn mask_prepared(&self, x: f64, z: f64, scratch: &mut QueryScratch) -> GroundClass {
        if scratch.sites.pad_at(x, z) != NO_SITE {
            return GroundClass::Pad;
        }
        if let Some(material) = scratch.sites.material_at(x, z) {
            return GroundClass::Paved(material);
        }
        let base = scratch.base.at(x, z);
        let value = self.evaluate(x, z, base, None, scratch);
        if (value - base) as f32 != 0.0 {
            GroundClass::Graded
        } else {
            GroundClass::Natural
        }
    }

    /// The nearer of the road's ray hit and the visible graded ground's: the base patches
    /// (bilinear) in tiles without a seam within the cap, the `GL0` triangles elsewhere, never
    /// ground a road covers.
    pub fn raycast_surface(
        &self,
        origin: [f64; 3],
        direction: [f64; 3],
        scratch: &mut QueryScratch,
    ) -> Option<[f64; 3]> {
        let road = self
            .roadbed
            .raycast(to_vector(origin), to_vector(direction))
            .map(|hit| {
                let hit = [hit.x, hit.y, hit.z].map(f64::from);
                let length2 = dot(direction, direction);
                (0..3)
                    .map(|a| (hit[a] - origin[a]) * direction[a])
                    .sum::<f64>()
                    / length2
            });
        let limit = road.unwrap_or(f64::INFINITY);
        let ground = self.march_ground(origin, direction, limit, true, scratch);
        let t = match (road, ground) {
            (Some(road), Some(ground)) => road.min(ground),
            (road, ground) => road.or(ground)?,
        };
        Some(along(origin, direction, t))
    }

    /// The first hit of a ray on the authored base (bilinear), for terrain brushes.
    pub fn raycast_base(
        &self,
        origin: [f64; 3],
        direction: [f64; 3],
        scratch: &mut QueryScratch,
    ) -> Option<[f64; 3]> {
        self.march_ground(origin, direction, f64::INFINITY, false, scratch)
            .map(|t| along(origin, direction, t))
    }

    // Prepares the queries of the lattice points in `prepared`, over `rect`, it grown by a `GL0`
    // step (the neighbours a hidden point reads, `TERRAIN-79`): the base samples one base cell
    // around it, the sites within the cap, and the seams within the cap the bake's first pass
    // lists over the rectangle's exact base range (their cone may bind that base, or a road seam
    // lies within the band): road seams in key order, then the pad seams. The runs of chain
    // segments and the sites whose bounds fail that test hold no listed seam and are skipped; the
    // other seams within the cap wait for [`Self::gather_rest`]. `O(P + V / 8 + K log K)` plus the
    // sites, for the `K` seams of the runs and sites that may bind.
    fn prepare(&self, prepared: [f64; 4], scratch: &mut QueryScratch) {
        // A hidden lattice point reads its neighbours one step on (`TERRAIN-79`): the seams,
        // coverage and base are those of the rectangle grown by that step.
        let rect = grown(prepared, GL0_M);
        if let Some(index) = self.query_index.filter(|index| index.ready_for(rect)) {
            if scratch.rect == Some(prepared)
                && scratch.index_identity == index.identity()
                && scratch.index_generation == index.generation()
            {
                return;
            }
            scratch.deltas.forget();
            let cell_m = BaseGrid::of(self.terrain).cell_m;
            scratch.base.fill(self.terrain, grown(rect, cell_m));
            scratch.window.clear();
            scratch.rest.clear();
            let window = grown(rect, CAP_M + WINDOW_PAD_M);
            let band = Level::Gl0.band_m(cell_m);
            let base = scratch.base.bilinear_range(rect);
            let unpruned = Self::unpruned(scratch);
            let binds = |seam: &Seam, band: f64| {
                unpruned
                    || may_bind(
                        seam.height_range(),
                        base,
                        box_distance(seam.box_xz(), rect),
                        band,
                    )
            };
            let found = index.gather(
                rect,
                &mut scratch.indexed_road_pieces,
                &mut scratch.indexed_coverage_pieces,
                &mut scratch.deck_pieces,
            );
            scratch
                .decks
                .gather(self.roadbed, rect, || base.1, Some(&scratch.deck_pieces));
            scratch.decks.ditches.gather(self.roadbed, &scratch.indexed_road_pieces, rect);
            if found {
                scratch.coverage.clear();
                gather_from_pieces(
                    self.roadbed,
                    rect,
                    &scratch.indexed_coverage_pieces,
                    &mut scratch.coverage,
                );
                // The first pass reads only the sites that may hold a point of the rectangle
                // or bind its base; the others wait for `gather_lift` and `gather_rest`
                // (`TERRAIN-78` round R4).
                scratch.sites.gather_first(
                    self.sites,
                    window,
                    &FirstPass::new(if scratch.decks.ditches.is_empty() {
                        rect
                    } else {
                        grown(rect, super::ditch::REACH)
                    }, base, unpruned),
                );
                scratch.decks.ditches.sites(&scratch.sites, rect);
                // Only the listed seams are sorted (`ROAD-116`): the window's road seams come
                // out in the order and with the duplicates dropped exactly as from the sorted
                // gather (a seam's listing reads its geometry alone, so a segment two pieces
                // share is listed for both or for neither). The rest stays in piece order, as
                // the index-free gather leaves it: its readers take minima, maxima and
                // emptiness only.
                let QueryScratch {
                    window: listed,
                    rest,
                    indexed_road_pieces,
                    ..
                } = &mut *scratch;
                self.roadbed.for_each_grounded_seam_from_pieces(
                    window,
                    indexed_road_pieces,
                    |[a, b], retained| {
                        let seam = Seam {
                            retained,
                            ..road_seam(a, b)
                        };
                        if binds(&seam, band) {
                            listed.push(seam);
                        } else {
                            let distance = box_distance(seam.box_xz(), rect);
                            if distance <= CAP_M + WINDOW_PAD_M {
                                rest.push((seam, distance));
                            }
                        }
                    },
                );
                listed.sort_unstable_by_key(Seam::order);
                listed.dedup_by_key(|seam| seam.key());
                scratch.walls.clear();
                self.roadbed.wall_seams_in_bounds(
                    window,
                    &scratch.indexed_road_pieces,
                    &mut scratch.wall_segments,
                );
                scratch
                    .walls
                    .extend(scratch.wall_segments.iter().map(|wall| {
                        let [a, b] = wall.points;
                        Seam {
                            kind: super::seams::SeamKind::Wall,
                            ..road_seam(a, b)
                        }
                    }));
                scratch
                    .portals
                    .gather(self.roadbed, rect, &scratch.indexed_road_pieces);
                let roads = scratch.window.len();
                scratch.rest_roads = scratch.rest.len();
                // A site's unlisted seams are sorted into `rest` when a reader asks for them.
                scratch.sites.for_each_pad_seam_where(
                    |bounds, _| meets(bounds, window),
                    |seam| {
                        if binds(&seam, 0.0) {
                            scratch.window.push(seam);
                        }
                    },
                );
                scratch.window[roads..].sort_unstable_by_key(Seam::key);
                scratch.site_rest = 0;
            } else {
                scratch.coverage.clear();
                scratch.sites.clear();
                scratch.walls.clear();
                scratch.portals.gather(self.roadbed, rect, &[]);
                scratch.site_rest = 2;
            }
            scratch.rect = Some(prepared);
            scratch.index_identity = index.identity();
            scratch.index_generation = index.generation();
            scratch.rest_ready = true;
            scratch.base_range = base;
            return;
        }
        let window = grown(rect, CAP_M + WINDOW_PAD_M);
        scratch.deltas.forget();
        let cell_m = BaseGrid::of(self.terrain).cell_m;
        scratch.base.fill(self.terrain, grown(rect, cell_m));
        gather_coverage(
            self.roadbed,
            rect,
            &mut scratch.grounded,
            &mut scratch.coverage,
        );
        let band = Level::Gl0.band_m(cell_m);
        let base = scratch.base.bilinear_range(rect);
        let unpruned = Self::unpruned(scratch);
        // The window's grounded pieces (for its walls and portals below) and bridge decks in one
        // walk of the roadbed's cells (`TERRAIN-90`).
        self.roadbed.grounded_and_deck_pieces_in_bounds(
            window,
            &mut scratch.pieces,
            &mut scratch.deck_pieces,
        );
        scratch
            .decks
            .gather(self.roadbed, rect, || base.1, Some(&scratch.deck_pieces));
        let QueryScratch {
            window: listed,
            rest,
            sites,
            ..
        } = scratch;
        listed.clear();
        rest.clear();
        let binds = |bounds: [f64; 4], heights: (f64, f64), band: f64| {
            unpruned || may_bind(heights, base, box_distance(bounds, rect), band)
        };
        self.roadbed.for_each_grounded_seam_in_bounds_where_indexed(
            window,
            &mut scratch.grounded,
            |bounds, heights| binds(bounds, heights, band),
            |[a, b], retained| {
                let seam = Seam {
                    retained,
                    ..road_seam(a, b)
                };
                if binds(seam.box_xz(), seam.height_range(), band) {
                    listed.push(seam);
                }
            },
        );
        // A segment two pieces share comes twice; key order is the nearest seam's tie order.
        listed.sort_unstable_by_key(Seam::order);
        listed.dedup_by_key(|seam| seam.key());
        let roads = listed.len();
        // The queries read the sites in any order (`SiteBuffer::gather_unordered`).
        sites.gather_unordered(self.sites, window);
        scratch.decks.ditches.gather(self.roadbed, &scratch.pieces, rect);
        scratch.decks.ditches.sites(sites, rect);
        // No sample names a pad seam, so it takes no band.
        sites.for_each_pad_seam_where(
            |bounds, heights| binds(bounds, heights, 0.0),
            |seam| {
                if binds(seam.box_xz(), seam.height_range(), 0.0) {
                    listed.push(seam);
                }
            },
        );
        listed[roads..].sort_unstable_by_key(Seam::key);
        self.roadbed
            .wall_seams_in_bounds(window, &scratch.pieces, &mut scratch.wall_segments);
        scratch.portals.gather(self.roadbed, rect, &scratch.pieces);
        scratch.walls.clear();
        scratch
            .walls
            .extend(scratch.wall_segments.iter().map(|wall| {
                let [a, b] = wall.points;
                Seam {
                    kind: super::seams::SeamKind::Wall,
                    ..road_seam(a, b)
                }
            }));
        scratch.rect = Some(prepared);
        scratch.rest_ready = false;
        scratch.site_rest = 2;
        scratch.base_range = base;
    }

    // The second pass's seams for a first-pass value below its base (`evaluate`): after an
    // indexed preparation, the unlisted seams of the sites that may lift such a value, once;
    // else every other seam, as `gather_rest`.
    fn gather_lift(&self, scratch: &mut QueryScratch) {
        let indexed = scratch.rect.is_some() && scratch.rest_ready;
        match scratch.site_rest {
            0 if indexed => self.gather_site_rest(scratch, true),
            1 if indexed => {}
            _ => self.gather_rest(scratch),
        }
    }

    // After an indexed preparation, whose `rest` holds the road seams first: gathers every site
    // of the window, or with `lift` the first pass's sites and those whose seams may lift a
    // first-pass value below its base, and puts their unlisted seams within the cap after the
    // road seams, in the sites' order. A first-pass value below its base is a listed seam's
    // upper bound or, in a conflict, a lower bound above one, so it is at least the lowest
    // listed seam height: a seam that cannot lift that floor at its site's distance lifts no
    // value. A complete first-pass buffer (a source that keeps every site) is not gathered
    // again. `O(sites gathered + their corners)`, each site tested in `O(1)`.
    fn gather_site_rest(&self, scratch: &mut QueryScratch, lift: bool) {
        let Some(prepared) = scratch.rect else {
            return;
        };
        let rect = grown(prepared, GL0_M);
        let window = grown(rect, CAP_M + WINDOW_PAD_M);
        let (base, unpruned) = (scratch.base_range, Self::unpruned(scratch));
        scratch.rest.truncate(scratch.rest_roads);
        let complete = scratch.sites.is_complete();
        #[cfg(any(test, feature = "test-support"))]
        let first_sites = scratch.sites.len();
        if !complete {
            if lift {
                // Less a slack, so rounding in a seam's interpolated height only keeps more.
                // A deck's bound may hold a value below every listed seam (`TERRAIN-90`): then
                // every site may lift it.
                let floor = if scratch.decks.is_empty() {
                    scratch
                        .window
                        .iter()
                        .map(|seam| seam.height_range().0)
                        .fold(f64::INFINITY, f64::min)
                        - 1.0e-6
                } else {
                    f64::NEG_INFINITY
                };
                scratch.sites.gather_first(
                    self.sites,
                    window,
                    &FirstPass::with_lift(rect, base, unpruned, floor),
                );
            } else {
                scratch.sites.gather_unordered(self.sites, window);
            }
            #[cfg(any(test, feature = "test-support"))]
            {
                let [lifts, added, full] = scratch.site_gathers.get();
                scratch.site_gathers.set(if lift {
                    [
                        lifts + 1,
                        added + (scratch.sites.len() - first_sites) as u32,
                        full,
                    ]
                } else {
                    [lifts, added, full + 1]
                });
            }
        }
        let QueryScratch { rest, sites, .. } = scratch;
        sites.for_each_pad_seam_where(
            |bounds, _| meets(bounds, window),
            |seam| {
                let distance = box_distance(seam.box_xz(), rect);
                if !unpruned
                    && !may_bind(seam.height_range(), base, distance, 0.0)
                    && distance <= CAP_M + WINDOW_PAD_M
                {
                    rest.push((seam, distance));
                }
            },
        );
        scratch.site_rest = if lift && !complete { 1 } else { 2 };
    }

    // Gathers the prepared rectangle's other seams within the cap into `rest`, once per
    // preparation: the road and pad seams of the window the first pass does not list, with their
    // box's distance from the rectangle. `O(P + V)` plus the sites' corners.
    fn gather_rest(&self, scratch: &mut QueryScratch) {
        if scratch.rect.is_some() && scratch.rest_ready && scratch.site_rest < 2 {
            self.gather_site_rest(scratch, false);
        }
        let Some(prepared) = scratch.rect.filter(|_| !scratch.rest_ready) else {
            return;
        };
        let rect = grown(prepared, GL0_M);
        let window = grown(rect, CAP_M + WINDOW_PAD_M);
        let band = Level::Gl0.band_m(scratch.base.grid().cell_m);
        let (base, unpruned) = (scratch.base_range, Self::unpruned(scratch));
        let QueryScratch { rest, sites, .. } = scratch;
        rest.clear();
        let mut sort = |seam: Seam, band: f64| {
            let distance = box_distance(seam.box_xz(), rect);
            if !unpruned
                && !may_bind(seam.height_range(), base, distance, band)
                && distance <= CAP_M + WINDOW_PAD_M
            {
                rest.push((seam, distance));
            }
        };
        self.roadbed.for_each_grounded_seam_in_bounds_where_indexed(
            window,
            &mut scratch.grounded,
            |_, _| true,
            |[a, b], retained| {
                sort(
                    Seam {
                        retained,
                        ..road_seam(a, b)
                    },
                    band,
                )
            },
        );
        sites.for_each_pad_seam(|seam| sort(seam, 0.0));
        scratch.rest_ready = true;
    }

    // Whether the test reference lists every gathered seam.
    #[cfg(any(test, feature = "test-support"))]
    fn unpruned(scratch: &QueryScratch) -> bool {
        scratch.unpruned
    }

    #[cfg(not(any(test, feature = "test-support")))]
    fn unpruned(_: &QueryScratch) -> bool {
        false
    }

    // Whether no seam comes within the cap of the prepared rectangle, listed or not.
    fn quiet(&self, scratch: &mut QueryScratch) -> bool {
        // A listed seam, or one already in `rest` (after an indexed preparation its road
        // seams, which every later gather keeps), answers without the sites' other seams.
        if !scratch.window.is_empty()
            || (scratch.rest_ready && !scratch.rest.is_empty())
            || scratch.decks.near()
        {
            return false;
        }
        self.gather_rest(scratch);
        scratch.window.is_empty() && scratch.rest.is_empty()
    }

    // Whether the seams already gathered for a wider `_near` window leave this point's local
    // rectangle quiet. This preserves the bilinear-base shortcut of [`Self::ground_height_at`]
    // without another piece/site gather for the common all-quiet case.
    fn quiet_for(&self, rect: [f64; 4], x: f64, z: f64, scratch: &mut QueryScratch) -> bool {
        if let Some(quiet) = self.tile_is_quiet(x, z, scratch) {
            return quiet;
        }
        self.gather_rest(scratch);
        if scratch.sites.hold_at(x, z).is_some() || scratch.decks.near_to(rect) {
            return false;
        }
        scratch
            .window
            .iter()
            .chain(scratch.rest.iter().map(|(seam, _)| seam))
            .all(|seam| box_distance(seam.box_xz(), rect) > CAP_M + WINDOW_PAD_M)
    }

    // [`TerrainQueryIndex::tile_is_quiet`], kept for the next point in the same tile of the same
    // index version (a vehicle's contacts): the answer is a function of the tile and the version.
    fn tile_is_quiet(&self, x: f64, z: f64, scratch: &mut QueryScratch) -> Option<bool> {
        let index = self.query_index?;
        let key = (index.identity(), index.generation(), TileKey::at(x, z));
        if let Some((kept, quiet)) = scratch.quiet_tile
            && kept == key
        {
            return quiet;
        }
        let quiet = index.tile_is_quiet(x, z);
        scratch.quiet_tile = Some((key, quiet));
        quiet
    }

    // The graded value at a point of the prepared window, with its pad from the gathered sites:
    // over the listed seams, then, for a ground point a cut's upper bound holds below its base, the
    // cones of the other seams whose lower bound may rise above that first-pass value. Their
    // upper bounds lie above the base, so `min(b, U)` keeps its operand and the overlap rule
    // returns the evaluation over every seam within the cap, bitwise.
    fn evaluate(
        &self,
        x: f64,
        z: f64,
        base: f64,
        road: Option<f32>,
        scratch: &mut QueryScratch,
    ) -> f64 {
        // The overlap rule reads the base under the bridge decks' bound (`TERRAIN-90`); the
        // second pass's test reads the base itself, as the bake's.
        let capped = if scratch.decks.is_empty() {
            base
        } else {
            base.min(scratch.decks.bound_at(x, z))
        };
        let mut first = self.value(x, z, capped, road, false, scratch);
        let band = Level::Gl0.band_m(scratch.base.grid().cell_m);
        let continued =
            road.is_some() && continues_ground(&scratch.walls, x, z, first.nearest_distance, band);
        if continued {
            first = self.value(x, z, capped, None, true, scratch);
        }
        // A covered point beside a road edge continues its visible neighbours' ground
        // (`TERRAIN-79`), as the bake does.
        if road.is_some() && !continued && !first.ground {
            return self.hidden_edge_value(x, z, &first, scratch);
        }
        // Only the overlap rule's values (a ground point's, or a covered one's naming a retained
        // seam, `ROAD-61` round R8e) can be lifted.
        if !first.ground || first.height >= base {
            return first.height;
        }
        self.gather_lift(scratch);
        let mut cones = first.cones;
        // The bake's rule past a portal row (`ROAD-61`): a hidden seam adds no cone.
        let past = scratch
            .portals
            .active()
            .filter(|portals| portals.past(x, z));
        for (seam, distance) in &scratch.rest {
            if may_lift(seam.height_range().1, first.height, *distance)
                && !past.is_some_and(|portals| portals.hides(seam, x, z))
                // At a portal row the ground continued is the far side's (`ROAD-61`).
                && !(continued && scratch.portals.hides_at_mouth(seam, x, z, band))
            {
                let at = seam.at(x, z);
                if at.distance <= CAP_M {
                    cones.add(at.height, at.distance, seam.retained);
                }
            }
        }
        let height = cones.ground(capped);
        #[cfg(any(test, feature = "test-support"))]
        if height != first.height {
            scratch.lifts.set(scratch.lifts.get() + 1);
        }
        height
    }

    // The edge rule's value at the covered `GL0` lattice point `(x, z)` whose inside-rule value
    // is `first` ([`super::edge`]): its six neighbours' rendered heights (memoized per
    // preparation with their coverage, so a neighbour's coverage is tested at most once; a
    // neighbour a road covers is hidden) and the prepared road seams within the crossing reach.
    // `O(6 x (K + candidates))` once per preparation, the neighbours' own values included.
    fn hidden_edge_value(&self, x: f64, z: f64, first: &Value, scratch: &mut QueryScratch) -> f64 {
        // Deeper than the crossing reach no lattice edge from the point crosses a seam, and the
        // rule leaves the arm.
        if first.nearest == NO_SEAM || first.nearest_distance >= CROSSING_REACH_M {
            return first.height;
        }
        let at = scratch.window[first.nearest as usize].at(x, z);
        let hidden = Hidden {
            at: [x, z],
            arm: first.height,
            height: at.height,
            depth: at.distance,
        };
        let (i, j) = ((x / GL0_M) as i64, (z / GL0_M) as i64);
        let mut heights = [None; 6];
        for (k, [di, dj]) in NEIGHBOURS.into_iter().enumerate() {
            let [ni, nj] = [i + di, j + dj];
            let (nx, nz) = (ni as f64 * GL0_M, nj as f64 * GL0_M);
            // A memoized neighbour's coverage is held with its delta: tested once.
            heights[k] = match scratch.deltas.entry([ni, nj]) {
                Some((delta, covered)) => (!covered).then(|| scratch.base.at(nx, nz) + delta),
                None => covered_height_in(&scratch.coverage, nx, nz).is_none().then(|| {
                    scratch.base.at(nx, nz) + self.evaluate_delta([ni, nj], None, scratch)
                }),
            };
        }
        if heights.iter().all(Option::is_none) {
            return first.height;
        }
        let QueryScratch {
            window,
            edge_candidates,
            ..
        } = scratch;
        edge_candidates.clear();
        edge_candidates.extend(
            (0..window.len() as u32).filter(|&index| may_cross(&window[index as usize], [x, z])),
        );
        hidden_value(&hidden, window, edge_candidates, |k| heights[k])
    }

    // The first-pass value at one point; with `continued`, the ground a covered point continues
    // across a structure mouth, at a portal row the far side's (`PortalWindow::hides_at_mouth`).
    // A covered point reads the cones wherever a listed seam is retained (`ROAD-61` round R8e),
    // `O(listed)` like the evaluation itself.
    fn value(
        &self,
        x: f64,
        z: f64,
        base: f64,
        road: Option<f32>,
        continued: bool,
        scratch: &QueryScratch,
    ) -> Value {
        let seams = &scratch.window;
        let band = Level::Gl0.band_m(scratch.base.grid().cell_m);
        let portals = scratch.portals.active();
        let all = (0..seams.len() as u32).map(Listed::unbounded).filter(|listed| {
            !(continued
                && portals.is_some_and(|portals| {
                    portals.hides_at_mouth(&seams[listed.index as usize], x, z, band)
                }))
        });
        let pad = scratch.sites.hold_at(x, z);
        let troughs = seams.iter().any(|seam| seam.retained);
        evaluate(x, z, base, road, pad, seams, all, band, portals, troughs)
    }

    // The rendered height of a `GL0` lattice point: the base plus the `f32` delta the bake
    // packs there.
    fn vertex(&self, [i, j]: [i64; 2], scratch: &mut QueryScratch) -> f64 {
        let (x, z) = (i as f64 * GL0_M, j as f64 * GL0_M);
        scratch.base.at(x, z) + self.delta([i, j], scratch)
    }

    // The `f32` delta the bake packs at one `GL0` lattice point, evaluated once per preparation
    // (`DeltaMemo`): a pure function of the point and the prepared inputs.
    fn delta(&self, [i, j]: [i64; 2], scratch: &mut QueryScratch) -> f64 {
        if let Some(delta) = scratch.deltas.get([i, j]) {
            return delta;
        }
        let (x, z) = (i as f64 * GL0_M, j as f64 * GL0_M);
        let road = covered_height_in(&scratch.coverage, x, z);
        self.evaluate_delta([i, j], road, scratch)
    }

    // [`Self::delta`] at a lattice point the memo does not hold, whose coverage is `road`:
    // evaluated and memoized with whether a road covers it.
    fn evaluate_delta(&self, [i, j]: [i64; 2], road: Option<f32>, scratch: &mut QueryScratch) -> f64 {
        let (x, z) = (i as f64 * GL0_M, j as f64 * GL0_M);
        let base = scratch.base.at(x, z);
        let delta = f64::from((self.evaluate(x, z, base, road, scratch) - base) as f32);
        scratch.deltas.set([i, j], delta, road.is_some());
        delta
    }

    // First `t` at which the ray meets the ground before `limit`: per 64 m tile, the base
    // cells where no seam lies within the cap (or always, for the authored base), else the
    // `GL0` cells below the tile's height bound, skipping hits a road covers.
    fn march_ground(
        &self,
        origin: [f64; 3],
        direction: [f64; 3],
        limit: f64,
        graded: bool,
        scratch: &mut QueryScratch,
    ) -> Option<f64> {
        let grid = BaseGrid::of(self.terrain);
        let world = [-grid.half[0], -grid.half[1], grid.half[0], grid.half[1]];
        let (entry, exit) = clip_xz(origin, direction, world)?;
        let (entry, exit) = (entry.max(0.0), exit.min(limit));
        if entry > exit {
            return None;
        }
        let mut hit = None;
        walk_cells(
            origin,
            direction,
            (entry, exit),
            [0.0, 0.0],
            TILE_M,
            |tx, tz, t0, t1| {
                let tile = [tx as f64 * TILE_M, tz as f64 * TILE_M];
                let rect = [tile[0], tile[1], tile[0] + TILE_M, tile[1] + TILE_M];
                if graded {
                    self.prepare(grown(rect, GL0_M), scratch);
                }
                hit = if !graded || self.quiet(scratch) {
                    self.march_base(origin, direction, (t0, t1), &grid, scratch)
                } else {
                    self.march_graded(origin, direction, (t0, t1), rect, scratch)
                };
                hit.is_none()
            },
        );
        hit
    }

    // First hit on the bilinear base cells along `[t0, t1]`.
    fn march_base(
        &self,
        origin: [f64; 3],
        direction: [f64; 3],
        (t0, t1): (f64, f64),
        grid: &BaseGrid,
        scratch: &mut QueryScratch,
    ) -> Option<f64> {
        let corner = [-grid.half[0], -grid.half[1]];
        let mut hit = None;
        walk_cells(
            origin,
            direction,
            (t0, t1),
            corner,
            grid.cell_m,
            |cx, cz, a, b| {
                let x0 = corner[0] + cx as f64 * grid.cell_m;
                let z0 = corner[1] + cz as f64 * grid.cell_m;
                let (x1, z1) = (x0 + grid.cell_m, z0 + grid.cell_m);
                // The base marcher borrows the query scratch but does not prepare graded inputs.
                // Invalidate their cached rectangle before replacing its base window.
                scratch.rect = None;
                scratch.deltas.forget();
                scratch.base.fill(self.terrain, [x0, z0, x1, z1]);
                let corners =
                    [(x0, z0), (x1, z0), (x0, z1), (x1, z1)].map(|(x, z)| scratch.base.at(x, z));
                hit = bilinear_hit(origin, direction, (a, b), [x0, z0], grid.cell_m, corners);
                hit.is_none()
            },
        );
        hit
    }

    // First visible hit on the `GL0` triangles of a tile along `[t0, t1]`.
    fn march_graded(
        &self,
        origin: [f64; 3],
        direction: [f64; 3],
        (t0, t1): (f64, f64),
        rect: [f64; 4],
        scratch: &mut QueryScratch,
    ) -> Option<f64> {
        // The ground outside footprints lies in `[min(b, H_lo), max(b, H_hi)]`; triangles that
        // straddle an edge rise at most the capped fill arm above a seam. Every seam within
        // the cap bounds it, so the sites' other seams are gathered (`quiet` may have answered
        // without them).
        self.gather_rest(scratch);
        let base_high = scratch.base.range(rect).1;
        let seam_high = scratch
            .window
            .iter()
            .chain(scratch.rest.iter().map(|(seam, _)| seam))
            .map(|seam| seam.height_range().1)
            .fold(f64::NEG_INFINITY, f64::max);
        let high = base_high.max(seam_high);
        let lowest =
            |a: f64, b: f64| (origin[1] + direction[1] * a).min(origin[1] + direction[1] * b);
        if lowest(t0, t1) > high {
            return None;
        }
        let mut hit = None;
        walk_cells(
            origin,
            direction,
            (t0, t1),
            [0.0, 0.0],
            GL0_M,
            |i, j, a, b| {
                if lowest(a, b) > high {
                    return true;
                }
                let [h00, h10, h01, h11] = [[i, j], [i + 1, j], [i, j + 1], [i + 1, j + 1]]
                    .map(|v| self.vertex(v, scratch));
                let (x0, z0) = (i as f64 * GL0_M, j as f64 * GL0_M);
                let (x1, z1) = (x0 + GL0_M, z0 + GL0_M);
                let triangles = [
                    [[x0, h00, z0], [x1, h10, z0], [x1, h11, z1]],
                    [[x0, h00, z0], [x1, h11, z1], [x0, h01, z1]],
                ];
                let t = triangles
                    .iter()
                    .filter_map(|triangle| ray_triangle(origin, direction, triangle))
                    .filter(|&t| t >= a && t <= b)
                    .fold(None, |best: Option<f64>, t| {
                        Some(best.map_or(t, |best| best.min(t)))
                    });
                if let Some(t) = t {
                    let [x, _, z] = along(origin, direction, t);
                    if covered_height_in(&scratch.coverage, x, z).is_none() {
                        hit = Some(t);
                    }
                }
                hit.is_none()
            },
        );
        hit
    }
}

// The `GL0` lattice cell holding a point and the point's place in it.
struct Cell {
    index: [i64; 2],
    fraction: [f64; 2],
}

impl Cell {
    fn at(x: f64, z: f64) -> Self {
        let index = [x, z].map(|value| (value / GL0_M).floor() as i64);
        let fraction = [
            (x - index[0] as f64 * GL0_M) / GL0_M,
            (z - index[1] as f64 * GL0_M) / GL0_M,
        ];
        Self { index, fraction }
    }

    // The cell grown by `ring` lattice steps.
    fn rect(&self, ring: i64) -> [f64; 4] {
        let [i, j] = self.index;
        [
            (i - ring) as f64 * GL0_M,
            (j - ring) as f64 * GL0_M,
            (i + 1 + ring) as f64 * GL0_M,
            (j + 1 + ring) as f64 * GL0_M,
        ]
    }

    // The triangle under the point: below the diagonal (`fx >= fz`) `(i, j)`, `(i + 1, j)`,
    // `(i + 1, j + 1)`; above it `(i, j)`, `(i, j + 1)`, `(i + 1, j + 1)`.
    fn vertices(&self) -> [[i64; 2]; 3] {
        let [i, j] = self.index;
        if self.fraction[0] >= self.fraction[1] {
            [[i, j], [i + 1, j], [i + 1, j + 1]]
        } else {
            [[i, j], [i, j + 1], [i + 1, j + 1]]
        }
    }

    // Barycentric weights of the point for `vertices`.
    fn weights(&self) -> [f64; 3] {
        let [fx, fz] = self.fraction;
        if fx >= fz {
            [1.0 - fx, fx - fz, fz]
        } else {
            [1.0 - fz, fz - fx, fx]
        }
    }
}

// `GL0` cells a side of a [`LatticeBlock`]: 8 m.
const BLOCK_CELLS: i64 = 16;
// Lattice points a side of a block's arrays: its cells' points and the next row and column.
const BLOCK_POINTS: usize = BLOCK_CELLS as usize + 2;

/// One 8 m block of the `GL0` lattice read by [`GradedSurface::ground_at_lattice`]: its
/// coverage raster and the values read so far (`NaN` while unread). Fixed-size, so a reader
/// holds it without allocating; reused from block to block.
pub struct LatticeBlock {
    // The block's first lattice point; `None` before the first read.
    origin: Option<[i64; 2]>,
    // Whether the block's window was prepared through the shared query index, and its
    // rectangle.
    indexed: bool,
    rect: [f64; 4],
    // The last tile's corner the index called quiet or not.
    quiet_tile: Option<([f64; 2], bool)>,
    road: [f32; BLOCK_POINTS * BLOCK_POINTS],
    vertex: [f64; BLOCK_POINTS * BLOCK_POINTS],
    ground: [f64; BLOCK_POINTS * BLOCK_POINTS],
}

impl Default for LatticeBlock {
    fn default() -> Self {
        Self {
            origin: None,
            indexed: false,
            rect: [0.0; 4],
            quiet_tile: None,
            road: [f32::NEG_INFINITY; BLOCK_POINTS * BLOCK_POINTS],
            vertex: [f64::NAN; BLOCK_POINTS * BLOCK_POINTS],
            ground: [f64::NAN; BLOCK_POINTS * BLOCK_POINTS],
        }
    }
}

impl LatticeBlock {
    // The slot of lattice point `(i, j)` of the block at `origin`.
    fn slot(origin: [i64; 2], [i, j]: [i64; 2]) -> usize {
        (i - origin[0]) as usize * BLOCK_POINTS + (j - origin[1]) as usize
    }

    /// The first lattice point of the block [`GradedSurface::ground_at_lattice`] reads lattice
    /// point `(i, j)` in: a reader keeping blocks apart passes it that block.
    pub fn origin_of(point: [i64; 2]) -> [i64; 2] {
        point.map(|index| index.div_euclid(BLOCK_CELLS) * BLOCK_CELLS)
    }

    /// Whether the block's reads go through the shared query index (else the gather
    /// reference's, a preparation a point); `false` before the first read.
    pub(crate) fn indexed(&self) -> bool {
        self.origin.is_some() && self.indexed
    }

    /// Forgets what the block read: its next read prepares it again (another view's ground).
    pub fn forget(&mut self) {
        self.origin = None;
    }
}

// Slots of a [`DeltaMemo`]: 16 x 16, one per lattice point of any 8 m block.
const DELTA_SLOTS: usize = 256;

// The lattice deltas ([`GradedSurface::delta`]) evaluated over the scratch's current inputs, so
// that the clustered reads of one preparation (a vehicle's contacts on the same few cells, a
// normal's stencil) evaluate each lattice point once, each with whether a road covers it (the
// edge rule's hidden samples test their neighbours' coverage, `TERRAIN-79`). Direct-mapped by the low four bits of
// each index, so the points of any 16 x 16 block never evict each other; a slot is valid only
// with the current stamp, so forgetting is `O(1)` (and `O(slots)` once in 2^32). Fixed-size:
// no allocation.
struct DeltaMemo {
    // The current stamp, never 0; a slot stamped 0 holds nothing.
    stamp: u32,
    stamps: [u32; DELTA_SLOTS],
    points: [[i64; 2]; DELTA_SLOTS],
    deltas: [f64; DELTA_SLOTS],
    covered: [bool; DELTA_SLOTS],
}

impl Default for DeltaMemo {
    fn default() -> Self {
        Self {
            stamp: 1,
            stamps: [0; DELTA_SLOTS],
            points: [[0; 2]; DELTA_SLOTS],
            deltas: [0.0; DELTA_SLOTS],
            covered: [false; DELTA_SLOTS],
        }
    }
}

impl DeltaMemo {
    fn slot([i, j]: [i64; 2]) -> usize {
        ((i & 15) | (j & 15) << 4) as usize
    }

    fn get(&self, point: [i64; 2]) -> Option<f64> {
        self.entry(point).map(|(delta, _)| delta)
    }

    // The held delta and whether a road covers the point.
    fn entry(&self, point: [i64; 2]) -> Option<(f64, bool)> {
        let slot = Self::slot(point);
        (self.stamps[slot] == self.stamp && self.points[slot] == point)
            .then(|| (self.deltas[slot], self.covered[slot]))
    }

    fn set(&mut self, point: [i64; 2], delta: f64, covered: bool) {
        let slot = Self::slot(point);
        self.stamps[slot] = self.stamp;
        self.points[slot] = point;
        self.deltas[slot] = delta;
        self.covered[slot] = covered;
    }

    // Every held delta is stale: the inputs it was evaluated over are being replaced.
    fn forget(&mut self) {
        self.stamp = self.stamp.wrapping_add(1);
        if self.stamp == 0 {
            self.stamps = [0; DELTA_SLOTS];
            self.stamp = 1;
        }
    }
}

// Whether `outer` holds `inner`, both `[min_x, min_z, max_x, max_z]`.
fn holds(outer: [f64; 4], inner: [f64; 4]) -> bool {
    outer[0] <= inner[0] && outer[1] <= inner[1] && inner[2] <= outer[2] && inner[3] <= outer[3]
}

fn normalized(v: [f64; 3]) -> [f64; 3] {
    let length = dot(v, v).sqrt();
    v.map(|c| c / length)
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn along(origin: [f64; 3], direction: [f64; 3], t: f64) -> [f64; 3] {
    [0, 1, 2].map(|axis| origin[axis] + direction[axis] * t)
}

fn to_vector(v: [f64; 3]) -> Vector3 {
    Vector3::new(v[0] as f32, v[1] as f32, v[2] as f32)
}

// The ray's `t` interval inside an XZ rectangle; `None` when it misses. A ray without XZ motion
// is inside for every `t` when its origin is.
/// Clips a ray to the XZ footprint, including vertical picks.
pub fn clip_xz(origin: [f64; 3], direction: [f64; 3], rect: [f64; 4]) -> Option<(f64, f64)> {
    let (mut t0, mut t1) = (f64::NEG_INFINITY, f64::INFINITY);
    for (axis, (lo, hi)) in [(0, (rect[0], rect[2])), (2, (rect[1], rect[3]))] {
        if direction[axis] == 0.0 {
            if origin[axis] < lo || origin[axis] > hi {
                return None;
            }
            continue;
        }
        let (a, b) = (
            (lo - origin[axis]) / direction[axis],
            (hi - origin[axis]) / direction[axis],
        );
        t0 = t0.max(a.min(b));
        t1 = t1.min(a.max(b));
    }
    if direction[0] == 0.0 && direction[2] == 0.0 {
        // A vertical ray: bounded by where it passes the world's height range, which the cell
        // tests find themselves; give it a finite span.
        let span = 1.0e6 / direction[1].abs().max(f64::MIN_POSITIVE);
        return Some((0.0, span));
    }
    (t0 <= t1).then_some((t0, t1))
}

// Visits the square cells of `size` (anchored at `corner`) the ray's XZ path crosses for `t`
// in `[t0, t1]`, in order, with the `t` interval inside each, until `visit` returns false.
/// Walks ray intervals in grid order until the visitor returns false.
pub fn walk_cells(
    origin: [f64; 3],
    direction: [f64; 3],
    (t0, t1): (f64, f64),
    corner: [f64; 2],
    size: f64,
    mut visit: impl FnMut(i64, i64, f64, f64) -> bool,
) {
    let start = [origin[0] + direction[0] * t0, origin[2] + direction[2] * t0];
    let mut cell = [0, 1].map(|axis| ((start[axis] - corner[axis]) / size).floor() as i64);
    let dir = [direction[0], direction[2]];
    let step = dir.map(|d| if d > 0.0 { 1 } else { -1 });
    let next = |axis: usize, cell: [i64; 2]| {
        if dir[axis] == 0.0 {
            return f64::INFINITY;
        }
        let edge = corner[axis] + (cell[axis] + i64::from(dir[axis] > 0.0)) as f64 * size;
        let o = if axis == 0 { origin[0] } else { origin[2] };
        (edge - o) / dir[axis]
    };
    let mut t = t0;
    // A ray crossing the whole world crosses at most this many cells.
    for _ in 0..1_000_000 {
        let exit = next(0, cell).min(next(1, cell)).min(t1);
        if !visit(cell[0], cell[1], t, exit) || exit >= t1 {
            return;
        }
        let axis = usize::from(next(1, cell) < next(0, cell));
        cell[axis] += step[axis];
        t = exit;
    }
}

// First `t` in `[t0, t1]` where the ray reaches the bilinear patch of a base cell with lower
// corner `corner`, side `size` and corner heights `[h00, h10, h01, h11]`.
fn bilinear_hit(
    origin: [f64; 3],
    direction: [f64; 3],
    (t0, t1): (f64, f64),
    corner: [f64; 2],
    size: f64,
    [h00, h10, h01, h11]: [f64; 4],
) -> Option<f64> {
    // u(t) = u0 + du t, v(t) = v0 + dv t; f(t) = height(u, v) - y(t) = a t^2 + b t + c.
    let (u0, du) = ((origin[0] - corner[0]) / size, direction[0] / size);
    let (v0, dv) = ((origin[2] - corner[1]) / size, direction[2] / size);
    let (ex, ez, exz) = (h10 - h00, h01 - h00, h11 - h10 - h01 + h00);
    let a = exz * du * dv;
    let b = ex * du + ez * dv + exz * (u0 * dv + v0 * du) - direction[1];
    let c = h00 + ex * u0 + ez * v0 + exz * u0 * v0 - origin[1];
    let f = |t: f64| (a * t + b) * t + c;
    if f(t0) >= 0.0 {
        return Some(t0);
    }
    let mut roots = [f64::INFINITY; 2];
    if a == 0.0 {
        if b != 0.0 {
            roots[0] = -c / b;
        }
    } else {
        let disc = b * b - 4.0 * a * c;
        if disc >= 0.0 {
            let q = -0.5 * (b + b.signum() * disc.sqrt());
            roots = [q / a, if q != 0.0 { c / q } else { f64::INFINITY }];
        }
    }
    roots
        .into_iter()
        .filter(|&t| t >= t0 && t <= t1)
        .fold(None, |best: Option<f64>, t| {
            Some(best.map_or(t, |best| best.min(t)))
        })
}

// Möller-Trumbore in `f64`: `t` of the ray's hit on a triangle (either side), if any.
/// Returns the signed ray parameter at a two-sided triangle intersection.
pub fn ray_triangle(
    origin: [f64; 3],
    direction: [f64; 3],
    [p0, p1, p2]: &[[f64; 3]; 3],
) -> Option<f64> {
    let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let (e1, e2) = (sub(*p1, *p0), sub(*p2, *p0));
    let p = cross(direction, e2);
    let det = dot(e1, p);
    if det == 0.0 {
        return None;
    }
    let s = sub(origin, *p0);
    let u = dot(s, p) / det;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = cross(s, e1);
    let v = dot(direction, q) / det;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    Some(dot(e2, q) / det)
}
