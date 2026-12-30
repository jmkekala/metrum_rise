// SPDX-License-Identifier: GPL-3.0-or-later

//! Tiles, level lattices and the tile bake (`TERRAIN-07`): the pointwise function sampled on a
//! level's lattice over one 64 m tile, with the two-pass exact pruning (`prune`), coverage,
//! packing into texels and rows, and the tile's inputs.
//!
//! A bake reads only its tile's window (the lattice grown by the cap or the band), so a tile's
//! bytes never depend on the batch, tile order or worker count.

use super::behind::rises_above_a_seam;
use super::coverage::{
    BoxedTriangle, covered_height_in, covered_height_in_boxed, covering_triangles, rasterize,
    triangle_box,
};
use super::deck::DeckWindow;
use super::edge::{CROSSING_REACH_M, EDGE_STEP_M, Hidden, NEIGHBOURS, hidden_value, may_cross};
use super::extras::{ExtraScratch, Named, square_extras};
use super::grade::{CAP_M, continues_ground, inside, may_lift};
use super::paving_edges::NamingReach;
use super::paving_lists::PieceScratch;
use super::portal::PortalWindow;
use super::prune::{
    BinGrid, BinLists, Lifted, ListChunk, bin_side, box_distance, finish_second_pass,
    list_first_pass, list_second_pass,
};
use super::sample::{
    AxisStop, BaseGrid, BaseWindow, Listed, NO_SEAM, Value, evaluate, evaluate_four,
};
use super::seams::{Seam, SeamScratch, gather_road_seams, gather_wall_seams};
use super::graded_sites::{NO_SITE, SiteBuffer, SiteSource};
use super::pad_walls::{PadInputs, PadWallScratch, WalledSides, build_pad_walls, walled_marks_of};
use super::walls::{WallFace, WallScratch, abutment_bottom, build_structure_walls, build_walls};
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::roadbed::{PieceId, RoadVec3, RoadbedSystem};
use crate::simulation::terrain::TerrainSystem;
use rayon::prelude::*;
use std::sync::{Arc, Mutex, PoisonError};

/// Tile side, metres; tiles are aligned to the world origin.
pub const TILE_M: f64 = 64.0;
// Extra window growth beyond the cap or band: gathering more seams changes no value.
const WINDOW_PAD_M: f64 = 1.0;
// Lattice rows per band of a tile's sampling (`TERRAIN-07-E`, T27 (a)): the unit the shared
// pool balances a batch's samples in, so a few dear tiles spread over every worker. Each
// sample's value is its own, so the bytes do not depend on it. Four rows, not 16: a steep
// tile's dear samples lie in a few rows near the road, and finer bands spread them (round 5:
// the worst Kuopio tile alone on four workers 2.67 -> 2.30 ms, bitwise).
const BAND_ROWS: usize = 4;
// The material word's pad bit (`TilePayload::texels`): bit 3, above the class's values 0-3 and
// below the edge's multiples of 16. The shader reads the class as `word & 7`.
const PAD_BIT: f32 = 8.0;
// The edge rule's pass (`TERRAIN-79`): the margin past a step that the boxes of the triangles a
// candidate's neighbours may lie in are grown by, metres (any margin gives the same bits: a
// triangle holds no point outside its closed box), and the candidates below which a tile's
// pass runs on its own worker.
const STEP_MARGIN_M: f64 = 0.01;
const PARALLEL_CANDIDATES: usize = 64;

/// A 64 m tile: `floor(x / 64 m)`, `floor(z / 64 m)`.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct TileKey {
    /// Tile column.
    pub x: i32,
    /// Tile row.
    pub z: i32,
}

impl TileKey {
    /// The tile holding a world XZ point.
    pub fn at(x: f64, z: f64) -> Self {
        Self {
            x: (x / TILE_M).floor() as i32,
            z: (z / TILE_M).floor() as i32,
        }
    }

    /// World XZ of the tile's lower corner.
    pub fn origin(self) -> [f64; 2] {
        [f64::from(self.x) * TILE_M, f64::from(self.z) * TILE_M]
    }
}

/// A sampling level of a tile, ordered finest first.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Level {
    /// 0.5 m, to 256 m from the camera.
    #[default]
    Gl0,
    /// 1 m.
    Gl1,
    /// 2 m.
    Gl2,
    /// The base lattice at a patch LOD step of `step` base cells (2, 4 or 8), plus the tile's
    /// sides.
    Gl3 {
        /// Base cells per lattice step.
        step: u8,
    },
}

impl Level {
    /// Lattice spacing in metres over a base of `cell_m` cells.
    pub fn spacing_m(self, cell_m: f64) -> f64 {
        match self {
            Self::Gl0 => 0.5,
            Self::Gl1 => 1.0,
            Self::Gl2 => 2.0,
            Self::Gl3 { step } => f64::from(step) * cell_m,
        }
    }

    /// How far beyond its lattice a tile's values read the ground, metres (`TERRAIN-79`): a
    /// hidden apron sample (at `GL0` any, at a coarse level one where a tile side's line crosses
    /// the apron) continues the ground of its `GL0` neighbours, one `GL0` step outside the
    /// lattice. The coverage triangles, the portal rows and the dirty selections reach it at
    /// every level; the bins at `GL0` only (a coarse apron corner reads every window seam).
    pub(super) fn edge_reach_m(self) -> f64 {
        EDGE_STEP_M
    }

    /// Footprint distance band `B = max(2 m, 3 x spacing)`: within it every sample names its
    /// nearest road seam.
    pub fn band_m(self, cell_m: f64) -> f64 {
        (3.0 * self.spacing_m(cell_m)).max(2.0)
    }

    /// Seam row capacity of one slot (`T7`): at least twice the measured maximum, the squares'
    /// extra candidates included (`TERRAIN-07-G` round 4 census of the Kuopio reference save,
    /// the 14,000-resident populated save and the 100k city: `GL0` 248, `GL1` 254, `GL2` 262,
    /// `GL3` 819 at step 8 on Kuopio). Below 2048, the texel's row field.
    pub fn seam_capacity(self) -> usize {
        match self {
            Self::Gl0 | Self::Gl1 | Self::Gl2 => 512,
            Self::Gl3 { .. } => 1664,
        }
    }

    /// How many pieces of material edges one slot holds (`T7`, `TERRAIN-07-C`): the most the texel's word
    /// names (nine bits, 0 for none, below the pad mark at 8192), as one lot of a church crosses a
    /// tile with 280 sides (`RENDER-108`); `GL3` takes its lattice bound like its seams (each
    /// lattice point names at most one edge).
    pub fn edge_capacity(self) -> usize {
        match self {
            Self::Gl0 | Self::Gl1 | Self::Gl2 => 510,
            Self::Gl3 { .. } => 128,
        }
    }

    /// The row texels a page sets aside per slot, at its most: the seams with their heights, 256
    /// texels of material edges (128 pieces) and the extra candidates. Its size does not follow the full
    /// [`Self::edge_capacity`], which few tiles come near: a tile with more takes a longer run, and
    /// a page grows for it alone.
    pub fn page_row_texels(self) -> usize {
        2 * self.seam_capacity() + 256 + self.extra_capacity()
    }

    /// Row texels of one slot for the exact mask's per-square extra candidates (T48 (a),
    /// `TERRAIN-07-G`): at least twice the measured maximum (round 4 census as for the seams:
    /// `GL0` 2,343 and `GL1` 1,546 on Kuopio, `GL2` 1,286 on the populated save, `GL3` 447). A
    /// texel's seam channel points at its square's list by one more than the list's first texel
    /// times 2048, so the capacity stays below 8192.
    pub fn extra_capacity(self) -> usize {
        match self {
            Self::Gl0 => 4800,
            Self::Gl1 => 3200,
            Self::Gl2 => 2600,
            Self::Gl3 { .. } => 960,
        }
    }
}

/// What a tile's values were baked from, compared exactly to adopt a preview's tile at commit:
/// the window's seam keys (heights included) in key order, the covering top triangles' bits
/// sorted, and the base revisions of the 512 m chunks under the window.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TileInputs {
    /// The road seam keys, sorted, then the wall seam keys the structure walls read, sorted
    /// (`TERRAIN-07-C`), then those walls' abutment bottoms at bridge mouths as seam keys, in
    /// the walls' order, then the portal rows' corner segments, each with its tunnel side, in
    /// key order (`ROAD-61`), then the keys of the road seams a tunnel's approach retains, in
    /// key order (round R8e).
    pub seams: Vec<[u64; 6]>,
    /// Top triangle vertex bits, sorted and unique.
    pub triangles: Vec<[u64; 9]>,
    /// `((chunk x, chunk z), revision)` per 512 m chunk under the window, sorted.
    pub base_revisions: Vec<((i32, i32), u64)>,
    /// The window's building sites in canonical order (`TERRAIN-07-C`): per site its
    /// footprint corner count and corner bits, its support height's bits, its surface count and
    /// per surface the material class, corner count and corner bits.
    pub sites: Vec<u32>,
    /// The keys of the bridge deck seams that may cap the base at the lattice (`TERRAIN-90`), in
    /// key order: kept apart from [`Self::seams`], so a span that becomes a bridge with its
    /// chains' bits unchanged changes the inputs.
    pub decks: Vec<[u64; 6]>,
    /// Local drain sections, stops and obstacles in geometry order.
    pub ditches: Vec<[u64; 6]>,
    /// The bits of the deck top triangles that may cap the base at the lattice, sorted and
    /// unique (`TERRAIN-90`).
    pub deck_triangles: Vec<[u64; 9]>,
}

/// Measurements of one bake, for `T1`, `T2` and `T7`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BakeStats {
    /// Seams in the window.
    pub window_seams: usize,
    /// Sum of the seams' first-pass reaches (the boxes their bins are visited in), metres.
    pub reach_sum_m: f64,
    /// Largest first-pass reach, metres.
    pub reach_max_m: f64,
    /// Pass 1's candidate seams over every sample (the bins' list lengths).
    pub listed: u64,
    /// Seams evaluated over every sample, both passes: pass 1's candidates before each sample's
    /// early exit, and pass 2's.
    pub candidates: u64,
    /// Ground samples the second pass finished: a cut's upper bound held them below the base.
    pub second_pass_samples: u32,
    /// The second pass's candidate seams over those samples, included in `candidates`.
    pub second_pass_candidates: u64,
    /// Ground samples whose evaluated cones conflict (`L > U`, where the ground takes `L`). A
    /// fill's `L` above the upper bound of a seam whose cone holds the base is not evaluated,
    /// and not counted: the ground is that `L` either way.
    pub conflicts: u32,
    /// Conflict samples within one lattice spacing of a road seam.
    pub seam_conflicts: u32,
    /// Lattice points moved onto a walled pad side (`TERRAIN-83`, `GL0` to `GL2`).
    pub pad_marks: u32,
    /// Ends of lattice edges across a walled pad side left on the tile's side, where the
    /// stretched cell stays (the tile-side fallback).
    pub pad_fallback: u32,
    /// Triangles whose marks name pad sides that do not meet at a corner, or points two corners
    /// would claim: left as marked.
    pub pad_unresolved: u32,
    /// Marks left unmoved past the slot's pad row capacity.
    pub pad_overflow: u32,
    /// Ends of walled pad sides given a mesh vertex (the lattice cell holding each moved onto it).
    pub pad_ends: u32,
    /// Ends of walled pad sides left without a vertex: a point of the cell holding the end lies
    /// on the tile's side or under a road.
    pub pad_ends_skipped: u32,
    /// Ends of walled pad sides near a tile side whose cell points the tile-side rule took to
    /// the side's crossing, their pad twin moved on (`TERRAIN-83` round W2a3).
    pub pad_ends_at_side: u32,
    /// Lattice edges across a walled pad side with an end on the tile's side whose next pair on
    /// the strip rule moved instead (`TERRAIN-84`): the side runs along the tile side.
    pub pad_strips: u32,
    /// Tile-side points moved along the tile side to where a walled pad side crosses it, so
    /// both tiles draw the wall's line there (`TERRAIN-85`, the exact tile sides).
    pub pad_sides: u32,
}

/// One baked tile at one level: the texels with their apron and the seam row, packed for
/// upload, with the inputs they came from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TilePayload {
    /// The tile.
    pub tile: TileKey,
    /// The level.
    pub level: Level,
    /// Lattice points per axis, apron included (`x`, `z`).
    pub samples: [usize; 2],
    /// Per lattice point, rows along +z, points along +x: `delta` (graded minus base, metres),
    /// `sdf` (distance to the nearest road seam clamped to the band, negative under a road;
    /// near a bridge or tunnel mouth the nearer of it and the mouth's row), that seam's index in [`Self::seams`] within the band or `-1`, and the
    /// material word `16 (e + 1) + 8 pad + class`: `class` the material class of the first site
    /// surface holding the point (0 none, 1 asphalt, 2 concrete), `pad` 1 where the point takes
    /// a building pad's height (in a pad, under no road; the live terrain brush holds those
    /// points, `TERRAIN-74`), `e` the index in [`Self::edges`] of the material edge piece the
    /// point names (`paving_edges.rs` `NamingReach`), else `-1`.
    pub texels: Vec<[f32; 4]>,
    /// The road seams the texels name, tile-local `[ax, az, bx, bz]` (metres from the tile
    /// origin), road on the left, in key order, then the bridge and tunnel mouth rows they
    /// name, the road on the left, in the wall seams' order.
    pub seams: Vec<[f32; 4]>,
    /// Each named seam's heights at its ends `a` and `b` (world metres), in [`Self::seams`]'
    /// order: the road top along the seam, which the cells' outer-band overlap compares the
    /// terrain with (T24 (a)).
    pub seam_heights: Vec<[f32; 2]>,
    /// The pieces of the material edges the texels name, the surface on the left, in key order:
    /// tile-local `[ax, az, bx, bz]`, then `[bend, soft_a, soft_b, code]` (`RENDER-108`): the
    /// tangent of a quarter of an arc's angle, positive with its centre on the left, 0 for a
    /// straight piece; the grass fringe's width at the two ends, metres; the surface's class,
    /// plus 8 where open ground lies beyond.
    pub edges: Vec<[[f32; 4]; 2]>,
    /// The exact mask's extra candidates per lattice square (T48 (a)): rows of [`Self::seams`]
    /// that no corner of the square names and that may be nearest at one of its points, then the
    /// numbers in [`Self::edges`] of the pieces its corners do not name and that may be needed in
    /// it. Lists back to back as row texels, each from a texel of its own: `(seams + 4096 x pieces,
    /// row, row, row)`, then four values a texel, zero padded.
    pub extras: Vec<[f32; 4]>,
    /// Per square with extra candidates, in lattice point order: the index of its lower corner
    /// in [`Self::texels`] and its list's first texel in [`Self::extras`].
    pub square_extras: Vec<(u32, u32)>,
    /// The walled pad sides' rows (`TERRAIN-83`): the segments the marked texels move onto,
    /// tile-local `[ax, az, bx, bz]`, the region on the left, then the corners two walled sides
    /// share (`[x, z, x, z]`). A marked texel's material word holds `8192 (row + 1)` above its
    /// `16 (e + 1) + 8 pad + class`; its delta is the height at the point it moves to.
    pub pad_rows: Vec<[f32; 4]>,
    /// The conflict walls along the road seams in the tile (`T2` (c)), seam by seam in key
    /// order, each seam's faces along it; then the structure walls along its wall seams
    /// (`TERRAIN-07-C`, T22 4 (a)), likewise.
    pub walls: Vec<WallFace>,
    /// The walled pad sides' faces (`TERRAIN-83`), side by side in canonical site order, each
    /// side's along it: from `0.1 m` below the seam to the wall's top, `1 cm` in front of the
    /// seam on the pad's side, the pad on the left. Packed after [`Self::walls`].
    pub pad_walls: Vec<WallFace>,
    /// Whether any sample is graded, covered, in a pad, paved or within the band of a seam or
    /// a material edge.
    pub graded: bool,
    /// Whether the drawn terrain rises above the road top along a seam the mask may take
    /// somewhere in the tile (T49 (c)): its cells draw the behind-the-road variant.
    pub behind: bool,
    /// What the tile was baked from.
    pub inputs: TileInputs,
    /// Bake measurements.
    pub stats: BakeStats,
}

impl BakeStats {
    // Adds the sample counts of one row band's passes (`TERRAIN-07-E`).
    fn add_counts(&mut self, band: &Self) {
        self.listed += band.listed;
        self.candidates += band.candidates;
        self.second_pass_samples += band.second_pass_samples;
        self.second_pass_candidates += band.second_pass_candidates;
        self.conflicts += band.conflicts;
        self.seam_conflicts += band.seam_conflicts;
    }
}

/// Why a tile cannot be represented (`T7`): nothing is dropped silently.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BakeError {
    /// More road seams are named than the level's slot holds.
    SeamCapacity {
        /// The tile.
        tile: TileKey,
        /// The level.
        level: Level,
        /// Seams named.
        count: usize,
        /// The level's capacity.
        capacity: usize,
    },
    /// More material edges are named than the level's slot holds.
    EdgeCapacity {
        /// The tile.
        tile: TileKey,
        /// The level.
        level: Level,
        /// Edges named.
        count: usize,
        /// The level's capacity.
        capacity: usize,
    },
    /// The squares' extra candidate lists take more row texels than the level's slot holds.
    ExtraCapacity {
        /// The tile.
        tile: TileKey,
        /// The level.
        level: Level,
        /// Row texels the lists take.
        count: usize,
        /// The level's capacity.
        capacity: usize,
    },
    /// The site source cannot answer rectangle queries without a scan (its index is being
    /// rebuilt): the caller prepares it and bakes again. Nothing is baked.
    SitesUnavailable,
}

impl BakeError {
    // The failing tile at its level, for the lowest-tile rule; none before any tile is baked.
    fn key(&self) -> Option<(Level, TileKey)> {
        match *self {
            Self::SeamCapacity { tile, level, .. }
            | Self::EdgeCapacity { tile, level, .. }
            | Self::ExtraCapacity { tile, level, .. } => Some((level, tile)),
            Self::SitesUnavailable => None,
        }
    }
}

/// One tile's bake buffers, reused across tiles: a tile holds them from its gathers to its rows
/// while its row bands sample on any worker.
#[derive(Default)]
pub(super) struct BakeScratch {
    seams: SeamScratch,
    window: Vec<Seam>,
    // The wall seams within the band of the lattice, in key order (`TERRAIN-07-C`): no cone,
    // so outside the window's grading seams; per seam its abutment bottom at a bridge's mouth.
    wall_seams: Vec<Seam>,
    wall_bottoms: Vec<Option<[f64; 2]>>,
    // The covered lattice points that continue the ground across a structure mouth.
    mouth_points: Vec<u32>,
    base: BaseWindow,
    xs: Vec<f64>,
    zs: Vec<f64>,
    // Per lattice column its bin column and base stop.
    columns: Vec<(u32, AxisStop)>,
    // Each seam's first-pass bin range `[x0, x1, z0, z1]`, empty as `[1, 0, 1, 0]`.
    seam_bins: Vec<[u32; 4]>,
    // The pass-1 listing's tasks' products (`TERRAIN-14`).
    list_chunks: Vec<ListChunk>,
    bins: BinGrid,
    // Each bin's lowest first-pass ground below the base, `+inf` without one.
    bin_floor: Vec<f64>,
    pairs: Vec<(u32, Listed)>,
    first: BinLists,
    // Per bin whether pass 1 lists a retained seam there (`ROAD-61` round R8e): its covered
    // points read the cones.
    trough_bins: Vec<bool>,
    second: BinLists,
    pieces: Vec<PieceId>,
    // The grounded top triangles that can cover the lattice, in visit order (the raster's), and
    // with their boxes those within the edge reach that cannot (`TERRAIN-79`).
    covering: Vec<[RoadVec3; 3]>,
    covering_ring: Vec<BoxedTriangle>,
    // Each covering triangle's `z` extent, for the raster's row bands.
    covering_spans: Vec<[f64; 2]>,
    // The tile's inputs, gathered before its samples; a bake hands them to its payload and
    // keeps the payload's old buffers.
    inputs: TileInputs,
    road: Vec<f32>,
    nearest: Vec<u32>,
    row_of: Vec<u32>,
    // Per row band its ground samples left below their base and its counts.
    bands: Vec<BandScratch>,
    sites: SiteBuffer,
    // Per lattice point: the canonical site whose footprint holds it, the material class, and
    // the nearest material edge within the band with its distance.
    pads: Vec<u32>,
    classes: Vec<u8>,
    edges_near: Vec<(u32, f64)>,
    walls: WallScratch,
    pad_walls: PadWallScratch,
    // The portal rows within the cap of the lattice, past which cones are hidden (`ROAD-61`),
    // and per wall seam whether it is a mouth row the mask names.
    portals: PortalWindow,
    mouth_rows: Vec<bool>,
    extras: ExtraScratch,
    paving_lists: PieceScratch,
    // The covering triangles that may hold a neighbour the edge rule reads off the lattice
    // (`TERRAIN-79`).
    edge_triangles: Vec<BoxedTriangle>,
    // The bridge decks that may cap the base at the lattice (`TERRAIN-90`), and per lattice point
    // their bound (empty without one) with the raster's buffers.
    decks: DeckWindow,
    deck_bound: Vec<f64>,
    deck_raster: (Vec<f64>, Vec<f64>, Vec<f32>),
}

// One row band's sampling products (`TERRAIN-07-E`): its ground samples left below their base
// for pass 2, its sample counts and whether a sample it finished is graded; and the edge rule's
// work on its rows (`TERRAIN-79`).
#[derive(Default)]
struct BandScratch {
    lifted: Vec<Lifted>,
    stats: BakeStats,
    graded: bool,
    // The covered samples within the crossing reach of their nearest seam (at a coarse level
    // those on the tile's sides only), by ascending index: the edge rule's candidates.
    edge: Vec<u32>,
    // The rule's deltas of those candidates it rewrites, by ascending index.
    edge_out: Vec<(u32, f32)>,
    // One candidate's seams that may cross its edges, and the triangles within a step of it.
    edge_seams: Vec<u32>,
    edge_local: Vec<BoxedTriangle>,
}

// Bake buffers not in use. A tile takes one set for its whole bake and its row bands read it on
// other workers, so the buffers belong to the tile, not to a worker; the pool holds as many as
// were ever in use at once.
static SCRATCHES: Mutex<Vec<BakeScratch>> = Mutex::new(Vec::new());

// Runs `op` with bake buffers from the pool and returns them after.
fn with_scratch<R>(op: impl FnOnce(&mut BakeScratch) -> R) -> R {
    let pool = || SCRATCHES.lock().unwrap_or_else(PoisonError::into_inner);
    let mut scratch = pool().pop().unwrap_or_default();
    let result = op(&mut scratch);
    pool().push(scratch);
    result
}

/// Bakes `tiles` at `level` into `out` (resized to one payload per tile, in tile order, its
/// buffers reused), in parallel on the shared pool, over the base, the roadbed's grounded
/// roads and the building sites of `sites`. Each tile reads only its own window, so the bytes
/// do not depend on the batch, the order or the worker count. Returns the error of the lowest
/// failing tile.
pub fn bake_tiles(
    terrain: &TerrainSystem,
    roadbed: &RoadbedSystem,
    sites: &impl SiteSource,
    tiles: &[TileKey],
    level: Level,
    out: &mut Vec<TilePayload>,
) -> Result<(), BakeError> {
    bake_tiles_with(terrain, roadbed, sites, tiles, level, Evaluation::Lanes, out)
}

/// How a bake evaluates its samples: the reference over every seam within the cap, or pruned,
/// one point at a time or a row's points in one bin together in lanes (the bake's own way).
/// The three give the same bits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Evaluation {
    Unpruned,
    // The lanes' reference in the tests.
    #[cfg(any(test, feature = "test-support"))]
    Scalar,
    Lanes,
}

// Points per lane group: one bin row at `GL1` (4 m bins of 1 m), half of one at `GL0`.
const LANES: usize = 4;

pub(super) fn bake_tiles_with(
    terrain: &TerrainSystem,
    roadbed: &RoadbedSystem,
    sites: &impl SiteSource,
    tiles: &[TileKey],
    level: Level,
    evaluation: Evaluation,
    out: &mut Vec<TilePayload>,
) -> Result<(), BakeError> {
    if !sites.ready() {
        return Err(BakeError::SitesUnavailable);
    }
    out.resize_with(tiles.len(), TilePayload::default);
    let inputs = Inputs {
        terrain,
        roadbed,
        sites,
    };
    let failure = crate::thread_pools::install(|| {
        out.par_iter_mut()
            .zip(tiles.par_iter())
            .filter_map(|(payload, &tile)| {
                with_scratch(|scratch| {
                    bake_tile(&inputs, tile, level, evaluation, None, scratch, payload).err()
                })
            })
            .min_by_key(BakeError::key)
    });
    failure.map_or(Ok(()), Err)
}

/// Bakes each `(level, tile)` of `wanted` (sorted and unique) unless `held` holds that tile
/// with the same inputs, in one pass on the shared pool (`TERRAIN-07-E` round 3, T27): each
/// bake gathers its window and assembles its inputs first ([`tile_inputs`]) and stops there
/// when they equal the held tile's, so a stage gathers each wanted tile once. On return
/// `held[i]` is `Some` for an adopted tile and `None` for a baked one, whose bake is `out[i]`
/// (`out` grown to at least one payload per wanted tile, its buffers reused; the payloads past
/// them are left as they are, so nothing is freed here). The bytes are the bake's whatever
/// `held` holds. Returns the error of the lowest failing `(level, tile)`.
pub(super) fn bake_unless_held(
    terrain: &TerrainSystem,
    roadbed: &RoadbedSystem,
    sites: &impl SiteSource,
    wanted: &[(Level, TileKey)],
    held: &mut [Option<Arc<TilePayload>>],
    out: &mut Vec<TilePayload>,
) -> Result<(), BakeError> {
    if !sites.ready() {
        return Err(BakeError::SitesUnavailable);
    }
    debug_assert_eq!(held.len(), wanted.len(), "one held slot per wanted tile");
    if out.len() < wanted.len() {
        out.resize_with(wanted.len(), TilePayload::default);
    }
    let inputs = Inputs {
        terrain,
        roadbed,
        sites,
    };
    let failure = crate::thread_pools::install(|| {
        out[..wanted.len()]
            .par_iter_mut()
            .zip(held.par_iter_mut())
            .zip(wanted.par_iter())
            .filter_map(|((payload, held), &(level, tile))| {
                let compare = held.as_deref().map(|held| &held.inputs);
                let staged = with_scratch(|scratch| {
                    bake_tile(
                        &inputs,
                        tile,
                        level,
                        Evaluation::Lanes,
                        compare,
                        scratch,
                        payload,
                    )
                });
                match staged {
                    Ok(Bake::Adopted) => None,
                    Ok(Bake::Baked) => {
                        *held = None;
                        None
                    }
                    Err(error) => {
                        *held = None;
                        Some(error)
                    }
                }
            })
            .min_by_key(BakeError::key)
    });
    failure.map_or(Ok(()), Err)
}

// What `bake_tile` did with a tile.
enum Bake {
    // Its inputs equal the held tile's: nothing sampled.
    Adopted,
    Baked,
}

// The lattice coordinates of one axis of a tile at `level`, apron included: the tile's sides,
// the lines between them and one spacing beyond each side. `GL3`'s lines are the base lattice's
// at its step: the world rules (cell 2, 4 or 8 m, sides in 128 m steps) make every step (4 to
// 64 m) divide the 64 m tile and put a base lattice line on every tile side, so they fall at the
// tile's own multiples like `GL0`-`GL2`'s (grid alignment A3: the out-of-phase `GL3` lattice
// went). Every value is an exact integer or half, so neighbours share border points and levels
// share their common points bitwise.
fn lattice_axis(origin_m: f64, level: Level, grid: &BaseGrid, axis: usize, out: &mut Vec<f64>) {
    out.clear();
    let spacing = level.spacing_m(grid.cell_m);
    debug_assert!(
        !matches!(level, Level::Gl3 { .. })
            || (TILE_M % spacing == 0.0 && (origin_m + grid.half[axis]) % spacing == 0.0),
        "the {level:?} lattice of a {} m cell is out of phase with the tile at {origin_m}",
        grid.cell_m
    );
    let steps = (TILE_M / spacing) as i64;
    out.extend((-1..=steps + 1).map(|i| origin_m + i as f64 * spacing));
}

/// Both lattice axes of a tile at `level` over the terrain's base lattice.
pub(super) fn lattice(
    terrain: &TerrainSystem,
    tile: TileKey,
    level: Level,
    xs: &mut Vec<f64>,
    zs: &mut Vec<f64>,
) {
    let grid = BaseGrid::of(terrain);
    let origin = tile.origin();
    lattice_axis(origin[0], level, &grid, 0, xs);
    lattice_axis(origin[1], level, &grid, 1, zs);
}

pub(super) fn grown(rect: [f64; 4], by: f64) -> [f64; 4] {
    [rect[0] - by, rect[1] - by, rect[2] + by, rect[3] + by]
}

pub(super) fn meets(a: [f64; 4], b: [f64; 4]) -> bool {
    a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
}

/// The window a tile's bake reads at `level`: its lattice rectangle grown by the cap or the
/// band, whichever is wider.
pub(super) fn window(rect: [f64; 4], band: f64) -> [f64; 4] {
    grown(rect, CAP_M.max(band) + WINDOW_PAD_M)
}

// What a bake reads.
struct Inputs<'a, S: ?Sized> {
    terrain: &'a TerrainSystem,
    roadbed: &'a RoadbedSystem,
    sites: &'a S,
}

// The covered lattice points that continue the ground across a structure mouth
// ([`continues_ground`]) take the ground's value, evaluated over every window seam, so a pruned
// bake equals the unpruned one by construction; their `sdf` and nearest seam stay the road's,
// so the mask is unchanged. At a tunnel's portal row the ground is the far side's: no seam on
// the approach's side of the row reaches them (`PortalWindow::hides_at_mouth`). Visits the lattice points within the band of each wall seam's box.
// `O(points within the band of the wall seams x (walls + window seams))`.
#[allow(clippy::too_many_arguments)]
fn continue_ground_at_mouths(
    (seams, walls): (&[Seam], &[Seam]),
    (xs, zs): (&[f64], &[f64]),
    road: &[f32],
    pad: impl Fn(usize) -> Option<f64>,
    base_at: impl Fn(usize, usize) -> f64,
    decks: &[f64],
    (nearest, band): (&[u32], f64),
    portals: Option<&PortalWindow>,
    points: &mut Vec<u32>,
    texels: &mut [[f32; 4]],
) {
    let span = |lines: &[f64], lo: f64, hi: f64| {
        lines.partition_point(|&v| v < lo - band)..lines.partition_point(|&v| v <= hi + band)
    };
    points.clear();
    for wall in walls {
        let area = wall.box_xz();
        for j in span(zs, area[1], area[3]) {
            for i in span(xs, area[0], area[2]) {
                let index = j * xs.len() + i;
                if road[index] == f32::NEG_INFINITY {
                    continue;
                }
                let (x, z) = (xs[i], zs[j]);
                let road_distance = match nearest[index] {
                    NO_SEAM => f64::INFINITY,
                    seam => seams[seam as usize].at(x, z).distance,
                };
                if continues_ground(walls, x, z, road_distance, band) {
                    points.push(index as u32);
                }
            }
        }
    }
    points.sort_unstable();
    points.dedup();
    for &index in points.iter() {
        let (i, j) = (index as usize % xs.len(), index as usize / xs.len());
        let (x, z, base) = (xs[i], zs[j], base_at(i, j));
        // At a portal row the ground continued is the far side's (`ROAD-61`).
        let all = (0..seams.len() as u32).map(Listed::unbounded).filter(|listed| {
            !portals.is_some_and(|portals| {
                portals.hides_at_mouth(&seams[listed.index as usize], x, z, band)
            })
        });
        // The overlap rule reads the base under the decks' bound (`TERRAIN-90`).
        let capped = decks.get(index as usize).map_or(base, |&bound| base.min(bound));
        let ground = evaluate(
            x,
            z,
            capped,
            None,
            pad(index as usize),
            seams,
            all,
            band,
            portals,
            false,
        );
        texels[index as usize][0] = (ground.height - base) as f32;
    }
}

// What the edge rule's pass reads of a bake (`TERRAIN-79`, [`super::edge`]).
struct EdgePass<'a> {
    level: Level,
    // The rectangle the bins cover: a point outside it is evaluated over every window seam.
    binned: [f64; 4],
    xs: &'a [f64],
    zs: &'a [f64],
    columns: &'a [(u32, AxisStop)],
    seams: &'a [Seam],
    road_count: usize,
    bins: &'a BinGrid,
    first: &'a BinLists,
    troughs: &'a [bool],
    base: &'a BaseWindow,
    road: &'a [f32],
    nearest: &'a [u32],
    // The covered points continuing the ground across a structure mouth, sorted.
    mouth_points: &'a [u32],
    sites: &'a SiteBuffer,
    // The bridge decks that may cap the base (`TERRAIN-90`).
    decks: &'a DeckWindow,
    band: f64,
    evaluation: Evaluation,
    portals: Option<&'a PortalWindow>,
}

impl EdgePass<'_> {
    // Rewrites the hidden samples the edge rule applies to: at `GL0` every one, at the coarse
    // levels those on the tile's sides, in the `GL0` form, so a side shared with any level
    // holds the same bits. The row bands listed the candidates while they sampled (`bands`,
    // [`BandScratch::edge`]: covered, within the crossing reach of the nearest seam), so no
    // lattice point is scanned here. A hidden sample reads its six `GL0` neighbours: a lattice
    // texel at `GL0`, else the value evaluated at the point (the neighbours one step outside a
    // `GL0` lattice, and every neighbour at a coarse level), with its coverage from the
    // covering triangles near it (`covering` and the ring `ring`, filtered into `triangles`,
    // reused, only around the candidates that read off the lattice) and its value as the bake
    // gives it ([`Self::ground_off_lattice`]). The values are computed band by band on the
    // shared pool, then written: a candidate reads only uncovered texels and writes only its
    // own covered one, so the order does not change a bit. `O(C x (6 + candidate seams x 6) +
    // R x (triangles near + seams listed or lifting))` for the `C` candidates of which `R` read
    // off the lattice, plus `O(T)` once for the `T` covering triangles where some do;
    // allocation-free once warm.
    fn run(
        &self,
        (covering, ring): (&[[RoadVec3; 3]], &[BoxedTriangle]),
        triangles: &mut Vec<BoxedTriangle>,
        bands: &mut [BandScratch],
        texels: &mut [[f32; 4]],
    ) {
        let count: usize = bands.iter().map(|rows| rows.edge.len()).sum();
        if count == 0 {
            return;
        }
        let (width, height) = (self.xs.len(), self.zs.len());
        let fine = self.level == Level::Gl0;
        // The box of the candidates that read a neighbour off the lattice (at `GL0` those on
        // the lattice's outer ring, at a coarse level every one), grown by the step (and a
        // margin): a triangle that may hold such a neighbour meets it.
        let mut hull = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        for &index in bands.iter().flat_map(|rows| rows.edge.iter()) {
            let (i, j) = (index as usize % width, index as usize / width);
            if !fine || i == 0 || j == 0 || i == width - 1 || j == height - 1 {
                let (x, z) = (self.xs[i], self.zs[j]);
                hull = [hull[0].min(x), hull[1].min(z), hull[2].max(x), hull[3].max(z)];
            }
        }
        triangles.clear();
        if hull[0] <= hull[2] {
            let hull = grown(hull, EDGE_STEP_M + STEP_MARGIN_M);
            triangles.extend(
                (covering.iter())
                    .map(|triangle| (triangle_box(triangle), *triangle))
                    .chain(ring.iter().copied())
                    .filter(|(area, _)| meets(*area, hull)),
            );
        }
        let (triangles, shared) = (&triangles[..], &*texels);
        let values = |rows: &mut BandScratch| {
            let BandScratch {
                edge,
                edge_out,
                edge_seams,
                edge_local,
                ..
            } = rows;
            edge_out.clear();
            for &index in edge.iter() {
                if let Some(delta) =
                    self.value_at(index as usize, triangles, edge_local, edge_seams, shared)
                {
                    edge_out.push((index, delta));
                }
            }
        };
        // A few candidates are not worth the pool's hand-over. On a pool worker (a batch's
        // bake) the install runs inline.
        if count < PARALLEL_CANDIDATES {
            bands.iter_mut().for_each(values);
        } else {
            crate::thread_pools::install(|| bands.par_iter_mut().for_each(values));
        }
        for &(index, delta) in bands.iter().flat_map(|rows| rows.edge_out.iter()) {
            texels[index as usize][0] = delta;
        }
    }

    // The rule's delta at the candidate texel `index`, `None` where it leaves the sample as
    // sampled (the arm). Reads only uncovered texels of `texels`, which the pass never writes;
    // the triangles near the candidate go into `local` once, if a neighbour lies off the
    // lattice, and its seams into `seams`.
    fn value_at(
        &self,
        index: usize,
        triangles: &[BoxedTriangle],
        local: &mut Vec<BoxedTriangle>,
        seams: &mut Vec<u32>,
        texels: &[[f32; 4]],
    ) -> Option<f32> {
        let (xs, zs) = (self.xs, self.zs);
        let (width, height) = (xs.len(), zs.len());
        let fine = self.level == Level::Gl0;
        let (i, j) = (index % width, index / width);
        let base_at = |i: usize, j: usize| {
            self.base
                .at_stops(&self.columns[i].1, &self.base.stop(1, zs[j]))
        };
        // A covered `GL0` point inside the lattice whose six neighbours are all covered keeps
        // its arm (no visible neighbour gives a line): skipped before its seam.
        let interior = (1..width - 1).contains(&i) && (1..height - 1).contains(&j);
        if fine
            && interior
            && NEIGHBOURS.iter().all(|&[di, dj]| {
                let n = (j as i64 + dj) as usize * width + (i as i64 + di) as usize;
                self.road[n] > f32::NEG_INFINITY
            })
        {
            return None;
        }
        let hidden = self.hidden(i, j, index)?;
        let mut gathered = false;
        let mut heights = [None; 6];
        for (k, [di, dj]) in NEIGHBOURS.into_iter().enumerate() {
            let (a, b) = (i as i64 + di, j as i64 + dj);
            let on_lattice = (0..width as i64).contains(&a) && (0..height as i64).contains(&b);
            heights[k] = if fine && on_lattice {
                let n = b as usize * width + a as usize;
                (self.road[n] == f32::NEG_INFINITY)
                    .then(|| base_at(a as usize, b as usize) + f64::from(texels[n][0]))
            } else {
                let [x, z] = hidden.at;
                if !gathered {
                    // Every neighbour lies within a step of the candidate on both axes.
                    gathered = true;
                    let near = grown([x, z, x, z], EDGE_STEP_M + STEP_MARGIN_M);
                    local.clear();
                    local.extend(triangles.iter().filter(|(area, _)| meets(*area, near)));
                }
                self.ground_off_lattice(
                    x + EDGE_STEP_M * di as f64,
                    z + EDGE_STEP_M * dj as f64,
                    local,
                )
            };
        }
        if heights.iter().all(Option::is_none) {
            return None;
        }
        self.candidates(i, j, hidden.at, seams);
        let value = hidden_value(&hidden, self.seams, seams, |k| heights[k]);
        Some((value - base_at(i, j)) as f32)
    }

    // The lattice point `(i, j)` (texel `index`) as a hidden sample of the rule: covered, its
    // nearest road seam ordinary and within the crossing reach (deeper, no edge from it crosses a
    // seam and the rule leaves the arm), not continuing the ground at a structure mouth. Its arm
    // is the inside rule's value, the same bits as the sampling's.
    fn hidden(&self, i: usize, j: usize, index: usize) -> Option<Hidden> {
        let named = self.nearest[index];
        if self.road[index] == f32::NEG_INFINITY
            || named as usize >= self.road_count
            || self.seams[named as usize].retained
            || self.mouth_points.binary_search(&(index as u32)).is_ok()
        {
            return None;
        }
        let (x, z) = (self.xs[i], self.zs[j]);
        let at = self.seams[named as usize].at(x, z);
        (at.distance < CROSSING_REACH_M).then(|| Hidden {
            at: [x, z],
            arm: inside(at.height, at.distance),
            height: at.height,
            depth: at.distance,
        })
    }

    // The road seams of the hidden point `(i, j)`'s bin that may cross a lattice edge from it,
    // into `out`: the bin lists every road seam within the band of it by ascending distance.
    fn candidates(&self, i: usize, j: usize, at: [f64; 2], out: &mut Vec<u32>) {
        out.clear();
        let bin = self
            .bins
            .index(self.columns[i].0, self.bins.of(1, self.zs[j]));
        for listed in self.first.of(bin) {
            if listed.distance > CROSSING_REACH_M {
                break;
            }
            if (listed.index as usize) < self.road_count
                && may_cross(&self.seams[listed.index as usize], at)
            {
                out.push(listed.index);
            }
        }
    }

    // The drawn ground at a `GL0` point off this bake's lattice, `None` where a road covers it:
    // the value a `GL0` bake gives the point, through the first pass over its bin's list and,
    // where a cut holds it below its base, over that list and the window seams that may lift
    // the first-pass value (`may_lift`), as the queries finish such a point: a seam neither
    // lists has a lower bound below that value and an upper bound above the base, so the value
    // is the reference over every window seam, bitwise (a point outside the bins: over every
    // window seam). The base plus the `f32` delta. `O(listed + window seams)`.
    fn ground_off_lattice(
        &self,
        x: f64,
        z: f64,
        triangles: &[BoxedTriangle],
    ) -> Option<f64> {
        if covered_height_in_boxed(triangles, x, z).is_some() {
            return None;
        }
        let base = self.base.at(x, z);
        // The overlap rule reads the base under the decks' bound (`TERRAIN-90`).
        let capped = base.min(self.decks.bound_at(x, z));
        let pad = self.sites.hold_at(x, z);
        let binned = self.binned;
        let in_bins = (binned[0]..=binned[2]).contains(&x) && (binned[1]..=binned[3]).contains(&z);
        let bin = self.bins.index(self.bins.of(0, x), self.bins.of(1, z));
        let at = |candidates: &mut dyn Iterator<Item = Listed>| {
            evaluate(
                x,
                z,
                capped,
                None,
                pad,
                self.seams,
                candidates,
                self.band,
                self.portals,
                self.troughs[bin],
            )
        };
        let every = || (0..self.seams.len() as u32).map(Listed::unbounded);
        if !in_bins {
            return Some(base + f64::from((at(&mut every()).height - base) as f32));
        }
        let listed = self.first.of(bin);
        let mut value = at(&mut listed.iter().copied());
        if self.evaluation != Evaluation::Unpruned && value.ground && value.height < base {
            let floor = value.height;
            let lifting = (0..self.seams.len() as u32).filter(|&index| {
                let seam = &self.seams[index as usize];
                may_lift(
                    seam.height_range().1,
                    floor,
                    box_distance(seam.box_xz(), [x, z, x, z]),
                )
            });
            let listed = listed.iter().map(|listed| listed.index);
            value = at(&mut listed.chain(lifting).map(Listed::unbounded));
        }
        Some(base + f64::from((value.height - base) as f32))
    }
}

// A texel's named seam: the window's seams (`0..seams.len()`), then the wall seams.
fn named_seam<'a>((seams, walls): (&'a [Seam], &'a [Seam]), index: usize) -> &'a Seam {
    if index < seams.len() {
        &seams[index]
    } else {
        &walls[index - seams.len()]
    }
}

// Names the bridge mouth rows (the wall seams with an abutment bottom) and the tunnel portal rows
// (`opens`, `ROAD-61`) in the mask (`TERRAIN-07-D` round 9): a lattice point within the band of a
// row that is nearer than its named seam, by the nearest order with the rows after the window's
// seams, names that row,
// its `sdf` the distance, negative where a road covers it. Coverage ends at the row, which is no
// road seam, so before the cut edge across a bridge mouth fell on the bilinear zero of the road
// seams' clamped distances, up to a metre past the row on the bridge's side, and the ground
// stopped short of the abutment wall there (the `bridge_t` `under_bridge` dashed line). At a
// portal the hill past the row stands up to the clearance above the deck, and the cut edge on the
// bilinear zero would leave a steep sliver of it standing in the mouth. Only the mask moves:
// heights are final. Returns the points named. `O(points within the band of the rows x rows)`.
#[allow(clippy::too_many_arguments)]
fn name_mouth_rows(
    seams: &[Seam],
    (walls, bottoms): (&[Seam], &[Option<[f64; 2]>]),
    opens: impl Fn(&Seam) -> bool,
    (xs, zs): (&[f64], &[f64]),
    road: &[f32],
    band: f64,
    nearest: &mut [u32],
    texels: &mut [[f32; 4]],
) -> u32 {
    let span = |lines: &[f64], lo: f64, hi: f64| {
        lines.partition_point(|&v| v < lo - band)..lines.partition_point(|&v| v <= hi + band)
    };
    let first_wall = seams.len() as u32;
    let mut named = 0;
    for (k, (row, bottom)) in walls.iter().zip(bottoms).enumerate() {
        if bottom.is_none() && !opens(row) {
            continue;
        }
        let code = first_wall + k as u32;
        let area = row.box_xz();
        for j in span(zs, area[1], area[3]) {
            for i in span(xs, area[0], area[2]) {
                let index = j * xs.len() + i;
                let (x, z) = (xs[i], zs[j]);
                let at = row.at(x, z);
                if at.distance >= band {
                    continue;
                }
                let current = nearest[index];
                let nearer = current == NO_SEAM || {
                    let other = named_seam((seams, walls), current as usize).at(x, z);
                    at.nearer_than(code, &other, current)
                };
                if !nearer {
                    continue;
                }
                named += u32::from(current == NO_SEAM || current < first_wall);
                nearest[index] = code;
                let covered = road[index] > f32::NEG_INFINITY;
                texels[index][1] = if covered { -at.distance } else { at.distance } as f32;
            }
        }
    }
    named
}

// Bakes one tile with `evaluation`. Its window's gathers and inputs come first; with `held`,
// the inputs of a held tile at the same level, a tile whose inputs equal them is that tile and
// is not sampled (`Bake::Adopted`, `out` untouched).
fn bake_tile(
    inputs: &Inputs<'_, impl SiteSource>,
    tile: TileKey,
    level: Level,
    evaluation: Evaluation,
    held: Option<&TileInputs>,
    scratch: &mut BakeScratch,
    out: &mut TilePayload,
) -> Result<Bake, BakeError> {
    let window = gather_window(inputs, tile, level, true, scratch);
    if held.is_some_and(|held| *held == scratch.inputs) {
        return Ok(Bake::Adopted);
    }
    let terrain = inputs.terrain;
    let BakeScratch {
        window: seams,
        wall_seams,
        wall_bottoms,
        mouth_points,
        base,
        xs,
        zs,
        columns,
        seam_bins,
        list_chunks,
        bins,
        bin_floor,
        pairs,
        first,
        trough_bins,
        second,
        covering,
        covering_ring,
        covering_spans,
        road,
        nearest,
        row_of,
        bands,
        sites,
        pads,
        classes,
        edges_near,
        walls,
        pad_walls,
        portals,
        mouth_rows,
        extras,
        paving_lists,
        edge_triangles,
        decks,
        deck_bound,
        deck_raster,
        inputs: gathered,
        ..
    } = scratch;
    let grid = BaseGrid::of(terrain);
    let band = level.band_m(grid.cell_m);
    let spacing = level.spacing_m(grid.cell_m);
    let naming = NamingReach::of(level, grid.cell_m);
    let origin = tile.origin();
    let rect = [xs[0], zs[0], xs[xs.len() - 1], zs[zs.len() - 1]];
    // Road seams first (indices `0..road_count`, in key order, the rows the texels name), then
    // the sites' pad seams in key order.
    let road_count = seams.len();
    sites.push_pad_seams(seams);
    base.fill(terrain, window);
    // The bridge decks' bound per lattice point (`TERRAIN-90`), empty without a deck near.
    let (upper, arms, low) = deck_raster;
    decks.raster((xs, zs), (upper, arms, low), deck_bound);
    let mut stats = BakeStats {
        window_seams: seams.len(),
        ..BakeStats::default()
    };

    // Pass 1's seams in each bin over the lattice, beside the coverage raster on the shared
    // pool (`TERRAIN-14`): their inputs and products are disjoint.
    // At `GL0` grown by the edge reach, so a list holds every seam that may change the ground of
    // the neighbours a hidden apron sample reads off the lattice (`TERRAIN-79`); a coarse level
    // reads such neighbours only at its apron's corners, over every window seam.
    let binned = if level == Level::Gl0 {
        grown(rect, level.edge_reach_m())
    } else {
        rect
    };
    bins.fill(base, binned, bin_side(spacing));
    let prune = evaluation != Evaluation::Unpruned;
    crate::thread_pools::install(|| {
        rayon::join(
            || {
                list_first_pass(
                    seams,
                    bins,
                    base,
                    band,
                    prune,
                    list_chunks,
                    seam_bins,
                    pairs,
                    &mut stats,
                );
                first.build(bins.len(), pairs);
                trough_bins.clear();
                trough_bins.extend((0..bins.len()).map(|bin| {
                    (first.of(bin).iter()).any(|listed| seams[listed.index as usize].retained)
                }));
            },
            || rasterize(covering, xs, zs, covering_spans, road),
        )
    });
    let shadow = portals.active();
    // Without sites every lattice point is outside pads and surfaces: the rasters stay empty,
    // which reads as no pad, class 0 and no edge. The nearest edges are searched in the row
    // bands below.
    let (width, count) = (xs.len(), xs.len() * zs.len());
    edges_near.clear();
    if sites.is_empty() {
        pads.clear();
        classes.clear();
    } else {
        sites.rasterize_pads(xs, zs, prune, pads);
        sites.rasterize_classes(xs, zs, prune, classes);
        edges_near.resize(count, (NO_SITE, f64::INFINITY));
    }

    // Sample every lattice point over pass 1's seams in bands of rows on the shared pool
    // (`TERRAIN-07-E`, T27 (a)), beside the nearest material edges' search in the same bands,
    // then finish the ground samples left below their base by pass 2, band by band. Bands
    // write disjoint rows and their counts are summed in band order.
    out.texels.clear();
    out.texels.resize(count, [0.0; 4]);
    nearest.clear();
    nearest.resize(count, NO_SEAM);
    let band_count = zs.len().div_ceil(BAND_ROWS);
    if bands.len() < band_count {
        bands.resize_with(band_count, BandScratch::default);
    }
    let bands = &mut bands[..band_count];
    columns.clear();
    columns.extend(xs.iter().map(|&x| (bins.of(0, x), base.stop(0, x))));
    let sampling = Sampling {
        xs,
        zs,
        columns,
        bins,
        first,
        troughs: trough_bins,
        seams,
        base,
        road,
        pads,
        sites,
        decks: deck_bound,
        band,
        spacing,
        evaluation,
        portals: shadow,
        fine: level == Level::Gl0,
    };
    let chunk = BAND_ROWS * width;
    let (xs, zs, edge_sites, classes) = (&*xs, &*zs, &*sites, &*classes);
    rayon::join(
        || {
            out.texels
                .par_chunks_mut(chunk)
                .zip(nearest.par_chunks_mut(chunk))
                .zip(bands.par_iter_mut())
                .enumerate()
                .for_each(|(index, ((texels, nearest), out))| {
                    // A tile without a deck near samples on the form without the deck's reads
                    // (`TERRAIN-90`), the same code as before decks were read.
                    if sampling.decks.is_empty() {
                        sampling.rows::<false>(index * BAND_ROWS, texels, nearest, out)
                    } else {
                        sampling.rows::<true>(index * BAND_ROWS, texels, nearest, out)
                    }
                })
        },
        || {
            edges_near
                .par_chunks_mut(chunk)
                .zip(zs.par_chunks(BAND_ROWS))
                .enumerate()
                .for_each(|(index, (nearest, zs))| {
                    let classes = &classes[index * chunk..][..nearest.len()];
                    edge_sites.nearest_edges((xs, zs), naming, classes, prune, nearest)
                })
        },
    );
    let mut graded = false;
    bin_floor.clear();
    bin_floor.resize(bins.len(), f64::INFINITY);
    let mut lifted = 0;
    for rows in bands.iter() {
        stats.add_counts(&rows.stats);
        graded |= rows.graded;
        lifted += rows.lifted.len();
        for sample in &rows.lifted {
            let floor = &mut bin_floor[sample.bin as usize];
            *floor = floor.min(sample.ground);
        }
    }
    if lifted > 0 {
        list_second_pass(seams, bins, band, bin_floor, seam_bins, pairs);
        second.build(bins.len(), pairs);
        let (seams, second) = (&*seams, &*second);
        graded |= out
            .texels
            .par_chunks_mut(chunk)
            .zip(bands.par_iter_mut())
            .enumerate()
            .map(|(index, (texels, rows))| {
                rows.stats = BakeStats::default();
                let first = (index * chunk) as u32;
                finish_second_pass(
                    seams,
                    second,
                    &rows.lifted,
                    (first, shadow),
                    texels,
                    &mut rows.stats,
                )
            })
            .reduce(|| false, |a, b| a | b);
        for rows in bands.iter() {
            stats.add_counts(&rows.stats);
        }
    }
    if !wall_seams.is_empty() {
        let pad = |index: usize| {
            let site = pads.get(index).copied().unwrap_or(NO_SITE);
            (site != NO_SITE).then(|| sites.height(site))
        };
        let base_at = |i: usize, j: usize| base.at_stops(&columns[i].1, &base.stop(1, zs[j]));
        continue_ground_at_mouths(
            (seams, wall_seams),
            (xs, zs),
            road,
            pad,
            base_at,
            deck_bound,
            (nearest, band),
            shadow,
            mouth_points,
            &mut out.texels,
        );
    }
    // The hidden samples beside a road edge (`TERRAIN-79`), on the finished visible values.
    let edges = EdgePass {
        level,
        binned,
        xs,
        zs,
        columns,
        seams,
        road_count,
        bins,
        first,
        troughs: trough_bins,
        base,
        road,
        nearest,
        mouth_points: if wall_seams.is_empty() {
            &[]
        } else {
            mouth_points
        },
        sites,
        decks,
        band,
        evaluation,
        portals: shadow,
    };
    edges.run((covering, covering_ring), edge_triangles, bands, &mut out.texels);
    // The bridge and tunnel mouths' rows in the mask, on the final names.
    let opens = |wall: &Seam| shadow.is_some_and(|portals| portals.opens(wall));
    mouth_rows.clear();
    mouth_rows.extend(
        wall_seams
            .iter()
            .zip(wall_bottoms.iter())
            .map(|(wall, bottom)| bottom.is_some() || opens(wall)),
    );
    if mouth_rows.iter().any(|&mouth| mouth) {
        let named = name_mouth_rows(
            seams,
            (wall_seams, wall_bottoms),
            opens,
            (xs, zs),
            road,
            band,
            nearest,
            &mut out.texels,
        );
        graded |= named > 0;
    }

    // The squares' extra candidates of the exact mask (T48 (a)), on the final names.
    let named = Named {
        seams: &seams[..],
        road_count,
        walls: &wall_seams[..],
        mouth: &mouth_rows[..],
    };
    // Beside them the pieces of the paving's edges a square's corners do not name.
    let edges = sites.edges();
    let mut list_seams =
        || square_extras(&named, (xs, zs), nearest, (&*bins, &*first), band, extras);
    let mut list_pieces = || paving_lists.list(edges, (xs, zs), (classes, edges_near), level, naming);
    if edges.is_empty() || matches!(level, Level::Gl3 { .. }) {
        list_seams();
        list_pieces();
    } else {
        crate::thread_pools::install(|| rayon::join(list_seams, list_pieces));
    }

    // The seam row: the named road seams in key order, then the named bridge and tunnel mouth
    // rows; the squares' extra candidates are named rows too.
    let seam_at = |index: usize| named_seam((&seams[..], &wall_seams[..]), index);
    row_of.clear();
    row_of.resize(seams.len() + wall_seams.len(), NO_SEAM);
    for &named in nearest.iter() {
        if named != NO_SEAM {
            row_of[named as usize] = 0;
        }
    }
    extras.mark_rows(row_of);
    out.seams.clear();
    out.seam_heights.clear();
    for (index, row) in row_of.iter_mut().enumerate() {
        if *row != NO_SEAM {
            *row = out.seams.len() as u32;
            let seam = seam_at(index);
            out.seams.push([
                (seam.a[0] - origin[0]) as f32,
                (seam.a[2] - origin[1]) as f32,
                (seam.b[0] - origin[0]) as f32,
                (seam.b[2] - origin[1]) as f32,
            ]);
            out.seam_heights.push([seam.a[1] as f32, seam.b[1] as f32]);
        }
    }
    for (texel, &named) in out.texels.iter_mut().zip(nearest.iter()) {
        if named != NO_SEAM {
            texel[2] = row_of[named as usize] as f32;
        }
    }
    extras.pack(row_of, &mut out.extras, &mut out.square_extras);

    // The edge row: the named and listed material edges in key order, and each texel's material
    // word.
    row_of.clear();
    row_of.resize(edges.len(), NO_SEAM);
    for &(named, _) in edges_near.iter() {
        if named != NO_SITE {
            row_of[named as usize] = 0;
        }
    }
    paving_lists.mark_rows(row_of);
    out.edges.clear();
    for (index, row) in row_of.iter_mut().enumerate() {
        if *row != NO_SEAM {
            *row = out.edges.len() as u32;
            out.edges.push(edges[index].row(origin));
        }
    }
    paving_lists.pack(row_of, &mut out.extras, &mut out.square_extras);
    let words = classes.iter().zip(edges_near.iter()).zip(pads.iter().zip(road.iter()));
    for (texel, ((&class, &(named, _)), (&site, &covered))) in out.texels.iter_mut().zip(words) {
        let edge = if named == NO_SITE {
            -1.0
        } else {
            row_of[named as usize] as f32
        };
        // The pad bit: the point takes the pad's height (`Class::Pad`: in a pad, under no road).
        let pad = if site != NO_SITE && covered == f32::NEG_INFINITY {
            PAD_BIT
        } else {
            0.0
        };
        texel[3] = 16.0 * (edge + 1.0) + pad + f32::from(class);
    }
    // The integer material word stays intact. Only a drain that sets the final
    // height gets a depth fraction, never a fill or a pad.
    if !decks.ditches.is_empty() {
        for (i, texel) in out.texels.iter_mut().enumerate() {
            if low[i] > 0.0 && texel[3] == 0.0 && texel[0] < 0.0 && texel[1] > 0.0 {
                let b = base.at(xs[i % xs.len()], zs[i / xs.len()]);
                if (deck_bound[i] - b) as f32 == texel[0] {
                    texel[3] = low[i];
                }
            }
        }
    }
    graded |= !out.edges.is_empty() || classes.iter().any(|&class| class != 0);

    // Conflict walls along the road seams, from the seams and the finished samples.
    let heights = |i: usize, j: usize| {
        let delta = out.texels[j * xs.len() + i][0];
        base.at_stops(&columns[i].1, &base.stop(1, zs[j])) + f64::from(delta)
    };
    build_walls(
        seams,
        road_count,
        tile,
        xs,
        zs,
        evaluation != Evaluation::Unpruned,
        shadow,
        heights,
        walls,
        &mut out.walls,
    );
    build_structure_walls(
        &seams[..road_count],
        (wall_seams, wall_bottoms),
        portals,
        tile,
        (xs, zs),
        heights,
        walls,
        &mut out.walls,
    );

    // The behind-the-road flag (T49 (c)), on the drawn terrain: the base plus the texel's
    // `f32` delta, as the cells draw it.
    let drawn = |i: usize, j: usize| {
        let delta = out.texels[j * xs.len() + i][0];
        base.at_stops(&columns[i].1, &base.stop(1, zs[j])) + f64::from(delta)
    };
    out.samples = [xs.len(), zs.len()];
    out.behind = rises_above_a_seam(out, (xs, zs), origin, drawn);
    // The walled pad sides (`TERRAIN-83`) last: their moved points change no other product.
    let pad_inputs = PadInputs {
        seams: &seams[..],
        sites: &*sites,
        portals: shadow,
        tile,
        level,
        lattice: (xs, zs),
        covered: |k: usize| road[k] > f32::NEG_INFINITY,
        base: |i: usize, j: usize| base.at_stops(&columns[i].1, &base.stop(1, zs[j])),
        prune: evaluation != Evaluation::Unpruned,
    };
    let pads = build_pad_walls(
        &pad_inputs,
        pad_walls,
        &mut out.texels,
        &mut out.pad_rows,
        &mut out.pad_walls,
    );
    (stats.pad_marks, stats.pad_fallback) = (pads.marks, pads.fallback);
    (stats.pad_unresolved, stats.pad_overflow) = (pads.unresolved, pads.overflow);
    (stats.pad_ends, stats.pad_ends_skipped) = (pads.ends, pads.ends_skipped);
    (stats.pad_ends_at_side, stats.pad_strips) = (pads.ends_at_side, pads.strips);
    stats.pad_sides = pads.sides;
    out.tile = tile;
    out.level = level;
    out.graded = graded;
    out.stats = stats;
    std::mem::swap(&mut out.inputs, gathered);
    let capacity = level.seam_capacity();
    if out.seams.len() > capacity {
        return Err(BakeError::SeamCapacity {
            tile,
            level,
            count: out.seams.len(),
            capacity,
        });
    }
    let capacity = level.edge_capacity();
    if out.edges.len() > capacity {
        return Err(BakeError::EdgeCapacity {
            tile,
            level,
            count: out.edges.len(),
            capacity,
        });
    }
    let capacity = level.extra_capacity();
    if out.extras.len() > capacity {
        return Err(BakeError::ExtraCapacity {
            tile,
            level,
            count: out.extras.len(),
            capacity,
        });
    }
    Ok(Bake::Baked)
}

// What the row bands of one tile read (`TERRAIN-07-E`, T27 (a)): the set-up's products, shared
// while the bands sample on any worker.
struct Sampling<'a> {
    xs: &'a [f64],
    zs: &'a [f64],
    columns: &'a [(u32, AxisStop)],
    bins: &'a BinGrid,
    first: &'a BinLists,
    troughs: &'a [bool],
    seams: &'a [Seam],
    base: &'a BaseWindow,
    road: &'a [f32],
    pads: &'a [u32],
    sites: &'a SiteBuffer,
    // Per lattice point the bridge decks' bound on the base (`TERRAIN-90`), empty without one.
    decks: &'a [f64],
    band: f64,
    spacing: f64,
    evaluation: Evaluation,
    portals: Option<&'a PortalWindow>,
    // `GL0`: the edge rule's candidates lie anywhere on the lattice, not only on a tile's sides.
    fine: bool,
}

impl Sampling<'_> {
    // Samples the lattice rows from `first_row` on into `texels` and `nearest` (those rows'
    // points, row-major) over pass 1's seams, a row's points in one bin together in lanes. A
    // ground sample left below its base goes to `out.lifted` for pass 2 (by its index in the
    // tile); every other value is final. A covered sample within the crossing reach of its
    // nearest seam (at a coarse level one on the tile's sides) goes to `out.edge`, the edge
    // rule's candidates. With `DECKS` the overlap rule reads each point's base under the decks'
    // bound (`TERRAIN-90`); without, no deck is near and the base is read as it is.
    // `O(points x their candidates)`, allocation-free once `out.lifted` and `out.edge` are warm.
    fn rows<const DECKS: bool>(
        &self,
        first_row: usize,
        texels: &mut [[f32; 4]],
        nearest: &mut [u32],
        out: &mut BandScratch,
    ) {
        let Self {
            xs,
            zs,
            columns,
            bins,
            first,
            troughs,
            seams,
            base,
            road,
            pads,
            sites,
            decks,
            band,
            spacing,
            evaluation,
            portals,
            fine,
        } = *self;
        out.lifted.clear();
        out.edge.clear();
        out.stats = BakeStats::default();
        out.graded = false;
        let lanes = if evaluation == Evaluation::Lanes {
            LANES
        } else {
            1
        };
        let (width, height) = (xs.len(), zs.len());
        let rows = texels.chunks_mut(width).zip(nearest.chunks_mut(width));
        for (j, (texels, nearest)) in (first_row..).zip(rows) {
            let z = zs[j];
            let row_side = fine || j == 1 || j == height - 2;
            let (bin_row, row_stop) = (bins.of(1, z), base.stop(1, z));
            let row = j * width;
            let mut i = 0;
            while i < width {
                // The run of this row's points in the bin of point `i`, at most `lanes` long.
                let bin_column = columns[i].0;
                let bin = bins.index(bin_column, bin_row);
                let mut run = 1;
                while run < lanes && i + run < width && columns[i + run].0 == bin_column {
                    run += 1;
                }
                let list = first.of(bin);
                out.stats.listed += (list.len() * run) as u64;
                let covering = |lane: usize| {
                    let height = road[row + i + lane];
                    (height > f32::NEG_INFINITY).then_some(height)
                };
                let pad = |lane: usize| {
                    let site = pads.get(row + i + lane).copied().unwrap_or(NO_SITE);
                    (site != NO_SITE).then(|| sites.height(site))
                };
                // Where no deck caps it, a point's capped base is its base.
                let capped = |lane: usize, base: f64| {
                    decks.get(row + i + lane).map_or(base, |&bound| base.min(bound))
                };
                let bare = |lane: usize| {
                    covering(lane).is_none()
                        && pad(lane).is_none()
                        && (!DECKS || decks[row + i + lane].is_infinite())
                };
                if list.is_empty() && (0..run).all(bare) {
                    // Nothing within reach or band and uncovered: `evaluate` returns the base
                    // itself, so the delta is zero and the distance the band, without reading
                    // the base.
                    texels[i..i + run].fill([0.0, band as f32, -1.0, 0.0]);
                    nearest[i..i + run].fill(NO_SEAM);
                    i += run;
                    continue;
                }
                // Lanes past the run repeat its last point; their values are dropped.
                let point = |lane: usize| xs[i + lane.min(run - 1)];
                let points: [f64; LANES] = std::array::from_fn(point);
                let bases: [f64; LANES] = std::array::from_fn(|lane| {
                    base.at_stops(&columns[i + lane.min(run - 1)].1, &row_stop)
                });
                // The overlap rule reads the base under the decks' bound (`TERRAIN-90`); the
                // delta and the second pass's test read the base itself.
                let graded_bases: [f64; LANES] = if !DECKS {
                    bases
                } else {
                    std::array::from_fn(|lane| capped(lane.min(run - 1), bases[lane]))
                };
                let roads: [Option<f32>; LANES] =
                    std::array::from_fn(|lane| covering(lane.min(run - 1)));
                let pad_heights: [Option<f64>; LANES] =
                    std::array::from_fn(|lane| pad(lane.min(run - 1)));
                let values: [Value; LANES] = if run == 1 {
                    let value = evaluate(
                        points[0],
                        z,
                        graded_bases[0],
                        roads[0],
                        pad_heights[0],
                        seams,
                        list.iter().copied(),
                        band,
                        portals,
                        troughs[bin],
                    );
                    [value; LANES]
                } else {
                    evaluate_four(
                        &points,
                        z,
                        &graded_bases,
                        &roads,
                        &pad_heights,
                        seams,
                        list.iter().copied(),
                        band,
                        portals,
                        troughs[bin],
                    )
                };
                for lane in 0..run {
                    let (x, base_m, value) = (points[lane], bases[lane], values[lane]);
                    out.stats.candidates += u64::from(value.evaluated);
                    let delta = (value.height - base_m) as f32;
                    let (in_band, near_seam) =
                        (value.sdf < band, value.nearest_distance <= spacing);
                    if evaluation != Evaluation::Unpruned && value.ground && value.height < base_m {
                        out.lifted.push(Lifted {
                            sample: (row + i + lane) as u32,
                            bin: bin as u32,
                            x,
                            z,
                            base: base_m,
                            capped: graded_bases[lane],
                            ground: value.height,
                            cones: value.cones,
                            near_seam,
                            in_band,
                        });
                    } else {
                        if value.conflict {
                            out.stats.conflicts += 1;
                            out.stats.seam_conflicts += u32::from(near_seam);
                        }
                        out.graded |= delta != 0.0 || in_band || pad_heights[lane].is_some();
                    }
                    texels[i + lane] = [delta, value.sdf as f32, -1.0, 0.0];
                    nearest[i + lane] = value.nearest;
                    // A superset of the rule's hidden samples ([`EdgePass::hidden`] decides on
                    // the final names): the margin covers the distance's recomputation there.
                    if roads[lane].is_some()
                        && value.nearest_distance < CROSSING_REACH_M + 1.0e-9
                        && (row_side || i + lane == 1 || i + lane == width - 2)
                    {
                        out.edge.push((row + i + lane) as u32);
                    }
                }
                i += run;
            }
        }
    }
}

/// The inputs a bake of `tile` at `level` records ([`TilePayload::inputs`]), gathered without
/// sampling (`TERRAIN-07-E`): the window's seams, the coverage's triangles, the portal rows,
/// the sites and the base revisions, by the bake's own set-up, so they equal the bake's inputs
/// exactly. `O(P + S log S + T log T + sites)` for the window, without the lattice's samples.
pub fn tile_inputs(
    terrain: &TerrainSystem,
    roadbed: &RoadbedSystem,
    sites: &impl SiteSource,
    tile: TileKey,
    level: Level,
    out: &mut TileInputs,
) -> Result<(), BakeError> {
    if !sites.ready() {
        return Err(BakeError::SitesUnavailable);
    }
    let inputs = Inputs {
        terrain,
        roadbed,
        sites,
    };
    with_scratch(|scratch| {
        gather_window(&inputs, tile, level, true, scratch);
        out.clone_from(&scratch.inputs);
    });
    Ok(())
}

/// The points the `GL0` bake of `tile` moves onto its walled pad sides (`TERRAIN-83`), with
/// their targets and heights, into `out`: its window gathered as [`bake_tiles`] gathers it but
/// for the drawn paving, which moves no height, for the queries' near-wall answer, on the
/// calling thread (no pool). `O(the window's gathers +
/// sides meeting the tile x window seams + walled sides x (their crossings x setters + points
/// near them x covering triangles))`, on pooled bake buffers.
pub(super) fn gl0_walled_marks(
    terrain: &TerrainSystem,
    roadbed: &RoadbedSystem,
    sites: &(impl SiteSource + ?Sized),
    tile: TileKey,
    out: &mut WalledSides,
) {
    let inputs = Inputs {
        terrain,
        roadbed,
        sites,
    };
    with_scratch(|scratch| {
        gather_window(&inputs, tile, Level::Gl0, false, scratch);
        let BakeScratch {
            window: seams,
            xs,
            zs,
            covering,
            sites: buffer,
            portals,
            pad_walls,
            ..
        } = scratch;
        buffer.push_pad_seams(seams);
        // Each lattice point's coverage by the raster's predicate, read only where a point may
        // be marked: no pool is entered (a query may run inside a worker's thread-local scratch).
        let width = xs.len();
        let inputs = PadInputs {
            seams: &seams[..],
            sites: &*buffer,
            portals: portals.active(),
            tile,
            level: Level::Gl0,
            lattice: (&xs[..], &zs[..]),
            covered: |k: usize| covered_height_in(covering, xs[k % width], zs[k / width]).is_some(),
            base: |_: usize, _: usize| 0.0,
            prune: true,
        };
        walled_marks_of(&inputs, pad_walls, out);
    });
}

/// The wall's top of the walled pad side passing within 1 cm of the world point `(x, z)` in the
/// bake of `tile` at `level`, its window gathered as [`bake_tiles`] gathers it: the true top a
/// face and the drawn bank between their vertices stand for (`TERRAIN-83` round W2a3's check).
/// `None` where no walled side passes.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn pad_wall_true_top(
    terrain: &TerrainSystem,
    roadbed: &RoadbedSystem,
    sites: &(impl SiteSource + ?Sized),
    (tile, level): (TileKey, Level),
    (x, z): (f64, f64),
) -> Option<f64> {
    let inputs = Inputs {
        terrain,
        roadbed,
        sites,
    };
    with_scratch(|scratch| {
        gather_window(&inputs, tile, level, true, scratch);
        let BakeScratch {
            window: seams,
            xs,
            zs,
            sites: buffer,
            portals,
            pad_walls,
            ..
        } = scratch;
        buffer.push_pad_seams(seams);
        let inputs = PadInputs {
            seams: &seams[..],
            sites: &*buffer,
            portals: portals.active(),
            tile,
            level,
            lattice: (&xs[..], &zs[..]),
            covered: |_: usize| false,
            base: |_: usize, _: usize| 0.0,
            prune: true,
        };
        super::pad_walls::true_top_at(&inputs, pad_walls, (x, z))
    })
}

/// The rectangle `[min_x, min_z, max_x, max_z]` a bake of `tile` at `level` reads its seams and
/// sites from: the lattice grown by the cap or the band, the window of [`tile_inputs`]. A site
/// snapshot holding it serves the bake.
pub fn bake_window(terrain: &TerrainSystem, tile: TileKey, level: Level) -> [f64; 4] {
    with_scratch(|scratch| {
        let band = level.band_m(BaseGrid::of(terrain).cell_m);
        lattice(terrain, tile, level, &mut scratch.xs, &mut scratch.zs);
        let (xs, zs) = (&scratch.xs, &scratch.zs);
        window([xs[0], zs[0], xs[xs.len() - 1], zs[zs.len() - 1]], band)
    })
}

// A bake's set-up up to its inputs: the lattice, the window's road and wall seams, its sites,
// the covering top triangles, the portal rows and the inputs they make, into `scratch`.
// Returns the window. The sites carry their drawn paving and its edges where `drawn`.
fn gather_window(
    inputs: &Inputs<'_, impl SiteSource + ?Sized>,
    tile: TileKey,
    level: Level,
    drawn: bool,
    scratch: &mut BakeScratch,
) -> [f64; 4] {
    let (terrain, roadbed) = (inputs.terrain, inputs.roadbed);
    let BakeScratch {
        seams: seam_scratch,
        window: seams,
        wall_seams,
        wall_bottoms,
        xs,
        zs,
        pieces,
        covering,
        covering_ring,
        sites,
        portals,
        base,
        decks,
        inputs: out,
        ..
    } = scratch;
    let band = level.band_m(BaseGrid::of(terrain).cell_m);
    lattice(terrain, tile, level, xs, zs);
    let rect = [xs[0], zs[0], xs[xs.len() - 1], zs[zs.len() - 1]];
    let window = window(rect, band);
    gather_road_seams(roadbed, window, seam_scratch, seams);
    gather_wall_seams(
        roadbed,
        grown(rect, band),
        seam_scratch,
        (wall_seams, wall_bottoms),
    );
    if drawn {
        sites.gather(inputs.sites, window);
    } else {
        sites.gather_ordered(inputs.sites, window);
    }
    covering_triangles(
        roadbed,
        xs,
        zs,
        level.edge_reach_m(),
        pieces,
        covering,
        covering_ring,
        &mut out.triangles,
    );
    portals.gather(
        roadbed,
        grown(rect, level.edge_reach_m()),
        &seam_scratch.pieces,
    );
    // The decks over the points the bake evaluates: the lattice and the neighbours one `GL0`
    // step off it the edge rule reads (`TERRAIN-79`), under the highest base there.
    let points = grown(rect, level.edge_reach_m());
    decks.gather(
        roadbed,
        points,
        || {
            base.fill(terrain, points);
            base.range(points).1
        },
        None,
    );
    decks.ditches.gather(roadbed, &seam_scratch.pieces, points);
    decks.ditches.sites(sites, points);
    decks.ditches.inputs(&mut out.ditches);
    decks.inputs(&mut out.decks, &mut out.deck_triangles);
    finish_inputs(
        terrain,
        window,
        seams,
        (wall_seams, wall_bottoms),
        portals,
        sites,
        out,
    );
    window
}

// The inputs once the window's road and wall seams, portal rows and sites are gathered and
// `out.triangles` holds the coverage's triangles.
fn finish_inputs(
    terrain: &TerrainSystem,
    window: [f64; 4],
    road_seams: &[Seam],
    (wall_seams, wall_bottoms): (&[Seam], &[Option<[f64; 2]>]),
    portals: &PortalWindow,
    sites: &SiteBuffer,
    out: &mut TileInputs,
) {
    out.seams.clear();
    out.seams.extend(road_seams.iter().map(Seam::key));
    out.seams.extend(wall_seams.iter().map(Seam::key));
    out.seams.extend(
        wall_seams
            .iter()
            .zip(wall_bottoms.iter())
            .filter_map(|(seam, bottom)| bottom.map(|bottom| abutment_bottom(seam, bottom).key())),
    );
    portals.inputs(&mut out.seams);
    // The retained road seams (`ROAD-61` round R8e): a span that becomes a tunnel's approach
    // keeps its chains' bits, and its ground changes all the same.
    out.seams.extend(road_seams.iter().filter(|seam| seam.retained).map(Seam::key));
    sites.inputs(&mut out.sites);
    base_revisions(terrain, window, &mut out.base_revisions);
}

// The base revisions of the 512 m chunks under `window`, in key order.
fn base_revisions(terrain: &TerrainSystem, window: [f64; 4], out: &mut Vec<((i32, i32), u64)>) {
    out.clear();
    let chunk = f64::from(RegionGraph::CHUNK_SIZE);
    let key = |value: f64| (value / chunk).floor() as i32;
    for cx in key(window[0])..=key(window[2]) {
        for cz in key(window[1])..=key(window[3]) {
            out.push(((cx, cz), terrain.height_revision_for_chunk((cx, cz))));
        }
    }
}
