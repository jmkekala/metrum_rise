// SPDX-License-Identifier: GPL-3.0-or-later

//! What the ground draws of the parcel system (`PARCEL-09` part 2, `PARCEL-11`; `docs/parcels.md`
//! sections 19.7, 19.15 and 20.19): the free and built parcels of a chunk as polygons, their
//! outlines, the zoned free parcels' exact fills ([`fill`], round V1) and the zoning drag's curb
//! lines as the road tool's line quads with the parcel system's bands. Rendering data only:
//! nothing here writes the book or the raster. (Until round V1 the zoned land was also drawn as a
//! tint of the zoned-land raster's 2 m texels; its stair edges stood beside the exact outlines,
//! and the fills replaced it.)
//!
//! **Chunks.** A chunk is the render chunk the zoning ground mask uses: chunk `(x, z)` is the
//! square from `512 (x, z)` metres, `(0, 0)` at the world's centre, the streaming core's ring.
//!
//! **Revisions.** A chunk's parcels' revision is a hash of what names them (block keys and
//! origins, free parcel keys and land uses, built parcel ids). Nothing is kept between calls: the
//! bridge reads the book's counters first ([`draw_epochs`]) and asks for revisions only when they
//! moved, so with nothing changed no chunk is read.
//!
//! **Which chunk draws a parcel.** A free parcel is drawn by the chunk that holds its block's
//! smallest outline vertex, a built parcel by the chunk that holds its own first vertex (its
//! smallest), so each is drawn once, whole, by one chunk.
//!
//! **Outlines off the core** (round T2b, `docs/parcels.md` 19.17). An [`OutlinePlan`] is all
//! the core is held for: the parcels, their strips, revision and ground box, no height. The
//! heights are read from the published surface (`SurfaceView`) in parallel, off the core; a
//! chunk's ground revision ([`ground_revision`]) moves only with a source height change in the
//! 512 m regions its outlines meet, so a terrain edit lays again only those chunks.
//!
//! **The parcels of the land being zoned** (round F3, [`rest`]): at every move of the zoning drag,
//! the blocks its lines touch are cut as its release will cut them, off the core, and each render
//! chunk that draws one is laid whole in place of its standing outlines; the stretch itself is a
//! curb line ([`curb_mesh`]).

use crate::nodes::sim::core::FrameQueries;
use crate::nodes::sim::paint::zoned_curbs;
use crate::simulation::parcels::book::{FreeBlock, ParcelBook};
use crate::simulation::parcels::frontage::{LineValue, MatchCounters, match_block};
use crate::simulation::parcels::types::{Block, Point};
use crate::simulation::terrain::TerrainSystem;
use crate::simulation::terrain::graded::{GradedSurface, QueryScratch};
use rayon::prelude::*;
use std::hash::{BuildHasher, Hash, Hasher};

/// Metres of a render chunk.
const CHUNK_MM: i64 = 512_000;
/// The longest piece of an outline edge, metres: edges are cut at most this long so the line
/// follows the ground between its points (the graded ground's 8 m cells).
pub(crate) const OUTLINE_STEP_M: f64 = 8.0;

// The fixed seed of every revision hash: revisions must be the same in every run.
const REVISION_SEED: u64 = 0x5041_494e_545f_5432;

fn revision_hasher() -> impl Hasher {
    foldhash::fast::FixedState::with_seed(REVISION_SEED).build_hasher()
}

/// The bridge's change gates: the book's counters as numbers that move whenever the zoned-land
/// raster, or the parcels drawn, may have changed. `[world, texels of the zoned-land raster
/// written]` gate the raster (round F2: it is derived from the parcels, `docs/parcels.md` 20.8),
/// `[world, cuts and drops, next built id, built count, line steps]` the parcels and their curb
/// lines (round F4: a step that zones only frontage kept empty cuts nothing); `world` is the
/// core's world generation, which a load or a new world advances. `O(1)`.
pub(crate) fn draw_epochs(book: &ParcelBook, world: u64) -> [u64; 6] {
    let free = book.free_counters();
    [
        world,
        free.texels_written,
        free.cuts + free.dropped,
        book.built().next_id(),
        book.built().len() as u64,
        book.counters().line_steps,
    ]
}

/// How a line on the ground is drawn: the look's number ([`Self::number`]) picks its colour,
/// width and dashes in the outline material's palette (`parcel_outlines.gd`, `LOOKS`; the
/// values' colours from `paint_values`). [`LOOK_COUNT`] numbers, the shader's palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OutlineLook {
    /// A free parcel zoned with a land use.
    Free,
    /// A free parcel whose building rectangle's centre is on no land use: not zoned.
    FreeUnzoned,
    /// A built parcel (quiet).
    Built,
    /// The zoning drag's stretch along the curb (round F3), in the chosen value's colour.
    Stretch,
    /// What a press at the pointer would take, and the parcel under it (round F4's hover).
    Hover,
    /// Zoned frontage along the curb in its value's colour (round F4, `docs/parcels.md` 20.8): a
    /// land use or keep empty, never erase.
    Curb(LineValue),
    /// A mark across the curb where a stretch's end snapped (round F4), in the stretch's colour.
    Snap,
    /// The zoning drag's stretch while it is too short for a parcel of its land use (round V1):
    /// the stretch's band hollow, so it says so before the words do.
    StretchShort,
    /// A zoned free parcel of the hover's parcel preview that the click would add or change
    /// (round F8): [`Self::Free`]'s frame, quieter, and its fill flagged ([`FILL_PREVIEW`]), so
    /// it reads as not yet zoned.
    FreePreview,
}

/// The looks there are: the outline material's palette holds this many (`parcel_outlines.gd`,
/// `LOOKS`; `parcel_line.gdshaderinc`, `LOOKS`).
pub(crate) const LOOK_COUNT: u8 = 18;

/// What a fill vertex of an [`OutlineLook::FreePreview`] parcel adds to its land use id in
/// [`OutlineMesh::fill_custom0`]: the fill shader draws it at its `preview_dim` share of the
/// opacity (`parcel_fill.gdshader`; `parcel_outlines.gd`, `HOVER_PREVIEW_DIM`).
pub(crate) const FILL_PREVIEW: u8 = 16;

/// The look number of the first curb look: a curb of value code `c` (1 to 10) is look
/// `CURB_LOOK_BASE + c`.
pub(crate) const CURB_LOOK_BASE: u8 = 4;

impl OutlineLook {
    /// The look's number in the outline material's palette: 0 to 4 the looks above
    /// [`Self::Curb`], [`CURB_LOOK_BASE`] plus the value's code for a curb (5 to 14; 12 and 13,
    /// the retired codes 8 and 9, unused), 15 a snap, 16 a stretch too short, 17 a free parcel
    /// of the hover's preview.
    pub(crate) fn number(self) -> u8 {
        match self {
            OutlineLook::Free => 0,
            OutlineLook::FreeUnzoned => 1,
            OutlineLook::Built => 2,
            OutlineLook::Stretch => 3,
            OutlineLook::Hover => 4,
            OutlineLook::Curb(value) => CURB_LOOK_BASE + value.code().max(1),
            OutlineLook::Snap => 15,
            OutlineLook::StretchShort => 16,
            OutlineLook::FreePreview => 17,
        }
    }
}

/// The parcels one chunk draws, in world metres: free ones by ascending block key in their
/// cut's order, then built ones by ascending id. Buffers reused between chunks.
#[derive(Default)]
pub(crate) struct ChunkParcels {
    /// Every polygon's vertices back to back, counter-clockwise, `[x, z]` metres.
    pub(crate) points: Vec<[f64; 2]>,
    /// Each polygon's first point.
    pub(crate) starts: Vec<u32>,
    /// Each polygon's look.
    pub(crate) looks: Vec<OutlineLook>,
    /// Each polygon's land use id (1 to 7), or 0: a free parcel not zoned.
    pub(crate) land_uses: Vec<u8>,
    /// Each painted block drawn, by ascending key, with its first polygon; its polygons run to
    /// the next block's first, or to [`Self::built_first`] (`parcels_in_chunk` only).
    pub(crate) blocks: Vec<(u64, u32)>,
    /// The first built parcel's polygon (`parcels_in_chunk` only).
    pub(crate) built_first: u32,
    /// The zoned frontage's curb lines (round F4): every line's points back to back, `[x, z]`
    /// metres, open, in the order of [`Self::curb_blocks`].
    pub(crate) curb_points: Vec<[f64; 2]>,
    /// Each curb line's first point.
    pub(crate) curb_starts: Vec<u32>,
    /// Each curb line's look ([`OutlineLook::Curb`] of its value).
    pub(crate) curb_looks: Vec<OutlineLook>,
    /// Each block drawn with curb lines (the painted blocks, the closed blocks kept empty only
    /// and the street sides of open land kept empty, [`open_kept`]), by ascending key, with its
    /// first curb line (`parcels_in_chunk` only).
    pub(crate) curb_blocks: Vec<(u64, u32)>,
    // scratch: the painted blocks or built parcels found
    found: Vec<u64>,
    keys: Vec<u64>,
    // the blocks the chunk draws that have no entry but frontage kept empty, ascending, with the
    // revision of the lines that can zone them (`kept_blocks`)
    kept: Vec<(u64, u64)>,
    // the street sides of open land kept empty the chunk draws, by ascending key, with their
    // curb lines (`open_kept`, round U4)
    open: Vec<(u64, open_kept::KeptLines)>,
    // scratch: line ids, and a block's curb lines in world millimetres
    line_ids: Vec<u64>,
    curbs: Vec<(LineValue, Vec<Point>)>,
}

impl ChunkParcels {
    fn clear(&mut self) {
        self.points.clear();
        self.starts.clear();
        self.looks.clear();
        self.land_uses.clear();
        self.blocks.clear();
        self.built_first = 0;
        self.curb_points.clear();
        self.curb_starts.clear();
        self.curb_looks.clear();
        self.curb_blocks.clear();
    }

    // The curb lines of `lines` (world millimetres) appended in their values' looks.
    fn push_curbs(&mut self, lines: &[(LineValue, Vec<Point>)]) {
        for (value, points) in lines {
            if points.len() < 2 {
                continue;
            }
            self.curb_starts.push(self.curb_points.len() as u32);
            (self.curb_points)
                .extend(points.iter().map(|p| [p[0] as f64 / 1000.0, p[1] as f64 / 1000.0]));
            self.curb_looks.push(OutlineLook::Curb(*value));
        }
    }

    /// Curb line `index`'s points.
    pub(crate) fn curb(&self, index: usize) -> &[[f64; 2]] {
        let end = (self.curb_starts.get(index + 1)).map_or(self.curb_points.len(), |&e| e as usize);
        &self.curb_points[self.curb_starts[index] as usize..end]
    }

    fn push(&mut self, polygon: impl Iterator<Item = Point>, look: OutlineLook, land_use: u8) {
        self.starts.push(self.points.len() as u32);
        self.points
            .extend(polygon.map(|p| [p[0] as f64 / 1000.0, p[1] as f64 / 1000.0]));
        self.looks.push(look);
        self.land_uses.push(land_use);
    }

    /// Polygon `index`'s points.
    pub(crate) fn polygon(&self, index: usize) -> &[[f64; 2]] {
        let end = self
            .starts
            .get(index + 1)
            .map_or(self.points.len(), |&e| e as usize);
        &self.points[self.starts[index] as usize..end]
    }
}

// The painted blocks chunk `chunk` draws (their smallest outline vertex lies in it), ascending,
// into `parcels.keys`. `O(c k log B)` for the `c` world cells under the chunk and their `k`
// blocks.
fn owned_blocks(book: &ParcelBook, chunk: [i32; 2], parcels: &mut ChunkParcels) {
    let world = book.world();
    let (lo, hi) = chunk_box(chunk);
    let (first, last) = (world.cell_of(lo), world.cell_of(hi));
    parcels.keys.clear();
    for i in first.0..=last.0 {
        for j in first.1..=last.1 {
            book.painted_blocks_in_chunk((i, j), &mut parcels.found);
            parcels.keys.extend_from_slice(&parcels.found);
        }
    }
    parcels.keys.sort_unstable();
    parcels.keys.dedup();
    parcels.keys.retain(|&key| {
        book.block(key).is_some_and(|block| {
            let p = block.input.outline[0];
            in_chunk([p[0] + block.origin[0], p[1] + block.origin[1]], chunk)
        })
    });
}

// The built parcels chunk `chunk` draws (their first vertex lies in it), ascending, into
// `parcels.found`. `O(c log n + k)`.
fn owned_built(book: &ParcelBook, chunk: [i32; 2], parcels: &mut ChunkParcels) {
    let (lo, hi) = chunk_box(chunk);
    let built = book.built();
    built.in_box(
        book.world(),
        [lo[0], lo[1], hi[0], hi[1]],
        &mut parcels.found,
    );
    parcels
        .found
        .retain(|&id| built.get(id).is_some_and(|r| in_chunk(r.polygon[0], chunk)));
}

/// The free parcels of the painted blocks and the built parcels chunk `chunk` draws, into `out`
/// (cleared first; see [`ChunkParcels`]). The book must be adopted (it panics while a road
/// commit's job holds it). `O(c k log B + P)` for the `P` points of its parcels.
pub(crate) fn parcels_in_chunk(book: &ParcelBook, chunk: [i32; 2], out: &mut ChunkParcels) {
    out.clear();
    owned_blocks(book, chunk, out);
    kept_blocks(book, chunk, out);
    open_kept_of(book, chunk, out);
    let keys = std::mem::take(&mut out.keys);
    for &key in &keys {
        let (Some(block), Some(entry)) = (book.block(key), book.free_block(key)) else {
            continue;
        };
        out.blocks.push((key, out.starts.len() as u32));
        push_free_parcels(out, block.origin, entry);
    }
    // the curb lines of the painted blocks, the closed blocks kept empty only and the street
    // sides of open land kept empty, by ascending key
    let kept = std::mem::take(&mut out.kept);
    let open = std::mem::take(&mut out.open);
    let mut curbs = std::mem::take(&mut out.curbs);
    let mut drawn: Vec<(u64, Curbs)> = (keys.iter().map(|&key| (key, Curbs::Painted)))
        .chain(kept.iter().map(|&(key, _)| (key, Curbs::Kept)))
        .chain(open.iter().enumerate().map(|(at, &(key, _))| (key, Curbs::Open(at))))
        .collect();
    drawn.sort_unstable_by_key(|&(key, _)| key);
    for (key, from) in drawn {
        curbs.clear();
        match from {
            // a painted block is the book's (closed or open), drawn from its entry's zoning
            Curbs::Painted => match (book.block(key), book.free_block(key)) {
                (Some(block), Some(entry)) => zoned_curbs(block, key, &entry.zoning, &mut curbs),
                (Some(block), None) => matched_curbs(book, block, key, &mut curbs),
                _ => {}
            },
            // a closed block with no entry draws the zoning its lines give it (kept empty)
            Curbs::Kept => {
                if let Some(block) = book.store().block(key) {
                    matched_curbs(book, block, key, &mut curbs);
                }
            }
            Curbs::Open(at) => curbs.extend(open[at].1.iter().cloned()),
        }
        if !curbs.is_empty() {
            out.curb_blocks.push((key, out.curb_starts.len() as u32));
            out.push_curbs(&curbs);
        }
    }
    out.curbs = curbs;
    out.open = open;
    out.kept = kept;
    out.keys = keys;
    out.built_first = out.starts.len() as u32;
    owned_built(book, chunk, out);
    let ids = std::mem::take(&mut out.found);
    for &id in &ids {
        if let Some(record) = book.built().get(id) {
            out.push(
                record.polygon.iter().copied(),
                OutlineLook::Built,
                record.land_use.id(),
            );
        }
    }
    out.found = ids;
}

// Where a curb line list of `parcels_in_chunk` comes from: a painted block, a closed block kept
// empty only, or a street side of open land kept empty (its index in `ChunkParcels::open`).
#[derive(Clone, Copy)]
enum Curbs {
    Painted,
    Kept,
    Open(usize),
}

// The curb lines of block `block` (key `key`) by the zoning the book's lines give it. `O(n)`
// and `match_block`'s.
fn matched_curbs(
    book: &ParcelBook,
    block: &crate::simulation::parcels::blocks::RoadBlock,
    key: u64,
    curbs: &mut Vec<(LineValue, Vec<Point>)>,
) {
    if let Ok(normal) = Block::new(&block.input) {
        let zoning = match_block(block, &normal, book.lines(), &mut MatchCounters::default());
        zoned_curbs(block, key, &zoning, curbs);
    }
}

// The street sides of open land kept empty chunk `chunk` draws, into `parcels.open`
// (`open_kept`).
fn open_kept_of(book: &ParcelBook, chunk: [i32; 2], parcels: &mut ChunkParcels) {
    let (store, lines) = (book.store(), book.lines());
    open_kept::open_kept_in_chunk(store, lines, chunk, &mut parcels.line_ids, &mut parcels.open);
}

// The blocks chunk `chunk` draws (their smallest outline vertex lies in it) that have no entry
// but frontage a keep-empty line can zone (its box grown by `T` meets theirs), ascending, into
// `parcels.kept`, each with a hash of the ids of the keep-empty and erase lines that can zone it:
// the only lines that zone a block with no land use, and a line's points never change under its
// id. `O(c k log B + k v + c' L)` for the `c` world cells under the chunk and their `k` blocks of
// `v` outline vertices, then the `L` lines of the `c'` cells those blocks' boxes touch; no match.
fn kept_blocks(book: &ParcelBook, chunk: [i32; 2], parcels: &mut ChunkParcels) {
    parcels.kept.clear();
    let (world, store, lines) = (book.world(), book.store(), book.lines());
    let (lo, hi) = chunk_box(chunk);
    let (first, last) = (world.cell_of(lo), world.cell_of(hi));
    let mut union: Option<[i64; 4]> = None;
    for i in first.0..=last.0 {
        for j in first.1..=last.1 {
            store.blocks_in_chunk((i, j), &mut parcels.line_ids);
            for &key in &parcels.line_ids {
                let Some(block) = store.block(key) else {
                    continue;
                };
                let p = block.input.outline[0];
                if book.free_block(key).is_some()
                    || !in_chunk([p[0] + block.origin[0], p[1] + block.origin[1]], chunk)
                {
                    continue;
                }
                let b = rest::block_box(block);
                union = Some(union.map_or(b, |u| {
                    [u[0].min(b[0]), u[1].min(b[1]), u[2].max(b[2]), u[3].max(b[3])]
                }));
                parcels.kept.push((key, 0));
            }
        }
    }
    let Some(union) = union else {
        return;
    };
    parcels.kept.sort_unstable();
    parcels.kept.dedup();
    lines.in_box(union, &mut parcels.line_ids);
    let near = |line: &crate::simulation::parcels::frontage::FrontageLine| {
        matches!(line.value, LineValue::KeepEmpty | LineValue::Erase)
    };
    if !(parcels.line_ids.iter()).any(|&id| lines.get(id).is_some_and(|l| l.value == LineValue::KeepEmpty)) {
        parcels.kept.clear();
        return;
    }
    let ids = &parcels.line_ids;
    parcels.kept.retain_mut(|(key, revision)| {
        let Some(block) = store.block(*key) else {
            return false;
        };
        let b = rest::block_box(block);
        let mut h = revision_hasher();
        let mut keeps = false;
        for &id in ids {
            let Some(line) = lines.get(id).filter(|l| near(l)) else {
                continue;
            };
            if rest::line_box(&line.points).is_some_and(|l| rest::boxes_meet(l, b)) {
                keeps |= line.value == LineValue::KeepEmpty;
                h.write_u64(id);
            }
        }
        *revision = h.finish();
        keeps
    });
}

// The free parcels of the painted block `entry` (origin `origin`) in its cut's order, in world
// metres, each with its look: zoned or not. `O(points)`.
fn push_free_parcels(out: &mut ChunkParcels, origin: Point, entry: &FreeBlock) {
    for (parcel, zoned) in entry.free_parcels().iter().zip(&entry.cut.land_use) {
        let (look, land_use) = match zoned {
            Some(use_) => (OutlineLook::Free, use_.id()),
            None => (OutlineLook::FreeUnzoned, 0),
        };
        let polygon = parcel
            .polygon
            .iter()
            .map(|p| [p[0] + origin[0], p[1] + origin[1]]);
        out.push(polygon, look, land_use);
    }
}

/// Chunk `chunk`'s parcels' revision: 0 when it draws none, else a hash of the keys and origins
/// of its painted blocks, their free parcels' keys (which hash their polygons) and land uses,
/// their zoning (the curb lines), the blocks it draws kept empty only with the ids of the lines
/// that can zone them (`kept_blocks`), the street sides of open land it draws kept empty with
/// their curb lines ([`open_kept`]), and its built parcels' ids (a built parcel's polygon never
/// changes under its id), land uses and generations. `scratch` takes the keys found. Adopt
/// first. `O(c k log B + p)` for the `p` parcels (no polygon is read), and a match of each street
/// side of open land near a keep-empty line round the chunk ([`open_kept`]; none without one).
pub(crate) fn parcels_revision(
    book: &ParcelBook,
    chunk: [i32; 2],
    scratch: &mut ChunkParcels,
) -> u64 {
    owned_blocks(book, chunk, scratch);
    owned_built(book, chunk, scratch);
    kept_blocks(book, chunk, scratch);
    open_kept_of(book, chunk, scratch);
    if scratch.keys.is_empty()
        && scratch.found.is_empty()
        && scratch.kept.is_empty()
        && scratch.open.is_empty()
    {
        return 0;
    }
    let mut h = revision_hasher();
    for &key in &scratch.keys {
        let (Some(block), Some(entry)) = (book.block(key), book.free_block(key)) else {
            continue;
        };
        h.write_u64(key);
        h.write_i64(block.origin[0]);
        h.write_i64(block.origin[1]);
        h.write_usize(entry.keys.len());
        for (&free, zoned) in entry.keys.iter().zip(&entry.cut.land_use) {
            h.write_u64(free);
            h.write_u8(zoned.map_or(0, |u| u.id()));
        }
        // its zoned frontage, which its curb lines draw (round F4)
        entry.zoning.hash(&mut h);
    }
    h.write_u8(0xfe);
    for &(key, lines) in &scratch.kept {
        h.write_u64(key);
        h.write_u64(lines);
    }
    // open land kept empty: its curb lines themselves (round U4; nothing without them, so a
    // chunk without any keeps its revision)
    if !scratch.open.is_empty() {
        h.write_u8(0xfd);
        for (key, lines) in &scratch.open {
            h.write_u64(*key);
            lines.hash(&mut h);
        }
    }
    h.write_u8(0xff);
    for &id in &scratch.found {
        if let Some(record) = book.built().get(id) {
            h.write_u64(id);
            h.write_u8(record.land_use.id());
            h.write_u32(record.build_generation);
        }
    }
    h.finish() | 1
}

// Chunk `chunk`'s square in world millimetres: its least corner and its greatest point.
fn chunk_box(chunk: [i32; 2]) -> (Point, Point) {
    let lo = [
        i64::from(chunk[0]) * CHUNK_MM,
        i64::from(chunk[1]) * CHUNK_MM,
    ];
    (lo, [lo[0] + CHUNK_MM - 1, lo[1] + CHUNK_MM - 1])
}

fn in_chunk(p: Point, chunk: [i32; 2]) -> bool {
    p[0].div_euclid(CHUNK_MM) == i64::from(chunk[0])
        && p[1].div_euclid(CHUNK_MM) == i64::from(chunk[1])
}

/// The outlines of a chunk's parcels as closed strips on the ground: each polygon's edges cut
/// into pieces of at most [`OUTLINE_STEP_M`], the first point repeated at the end. The caller
/// sets each point's height (`[x, y, z]`, `y` left 0). Buffers reused.
#[derive(Default)]
pub(crate) struct OutlineStrips {
    /// Every strip's points back to back.
    pub(crate) points: Vec<[f64; 3]>,
    /// Each strip's first point.
    pub(crate) starts: Vec<u32>,
    /// Each strip's look.
    pub(crate) looks: Vec<OutlineLook>,
}

impl OutlineStrips {
    /// The strips of `parcels`. `O(P + L / step)` for their `P` points and outline length `L`.
    pub(crate) fn fill(&mut self, parcels: &ChunkParcels) {
        self.points.clear();
        self.starts.clear();
        self.looks.clear();
        for index in 0..parcels.starts.len() {
            let polygon = parcels.polygon(index);
            if polygon.len() < 2 {
                continue;
            }
            self.starts.push(self.points.len() as u32);
            self.looks.push(parcels.looks[index]);
            for (k, &a) in polygon.iter().enumerate() {
                let b = polygon[(k + 1) % polygon.len()];
                let length = (b[0] - a[0]).hypot(b[1] - a[1]);
                let pieces = (length / OUTLINE_STEP_M).ceil().max(1.0) as usize;
                for piece in 0..pieces {
                    let t = piece as f64 / pieces as f64;
                    self.points
                        .push([a[0] + (b[0] - a[0]) * t, 0.0, a[1] + (b[1] - a[1]) * t]);
                }
            }
            let first = self.points[*self.starts.last().expect("pushed above") as usize];
            self.points.push(first);
        }
        for index in 0..parcels.curb_starts.len() {
            self.push_open(parcels.curb(index), parcels.curb_looks[index]);
        }
    }

    // An open strip through `line` (metres) in look `look`, each piece at most
    // [`OUTLINE_STEP_M`] long.
    fn push_open(&mut self, line: &[[f64; 2]], look: OutlineLook) {
        if line.len() < 2 {
            return;
        }
        self.starts.push(self.points.len() as u32);
        self.looks.push(look);
        for pair in line.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let length = (b[0] - a[0]).hypot(b[1] - a[1]);
            let pieces = (length / OUTLINE_STEP_M).ceil().max(1.0) as usize;
            for piece in 0..pieces {
                let t = piece as f64 / pieces as f64;
                self.points
                    .push([a[0] + (b[0] - a[0]) * t, 0.0, a[1] + (b[1] - a[1]) * t]);
            }
        }
        let last = line[line.len() - 1];
        self.points.push([last[0], 0.0, last[1]]);
    }

    /// The strips of open lines `lines` (world millimetres), each in its look, cut as
    /// [`Self::fill`] cuts a polygon's edges, not closed. `O(P + L / step)`.
    pub(crate) fn fill_lines(&mut self, lines: &[(&[Point], OutlineLook)]) {
        self.points.clear();
        self.starts.clear();
        self.looks.clear();
        let mut metres = Vec::new();
        for &(line, look) in lines {
            metres.clear();
            metres.extend(line.iter().map(|p| [p[0] as f64 / 1000.0, p[1] as f64 / 1000.0]));
            self.push_open(&metres, look);
        }
    }

    /// Strip `index`'s points.
    pub(crate) fn strip(&self, index: usize) -> &[[f64; 3]] {
        let end = self
            .starts
            .get(index + 1)
            .map_or(self.points.len(), |&e| e as usize);
        &self.points[self.starts[index] as usize..end]
    }

    /// Strip `index`'s points, to set their heights.
    #[cfg(test)]
    pub(crate) fn strip_mut(&mut self, index: usize) -> &mut [[f64; 3]] {
        let end = self
            .starts
            .get(index + 1)
            .map_or(self.points.len(), |&e| e as usize);
        &mut self.points[self.starts[index] as usize..end]
    }

    /// Lays every point on the graded ground the terrain renders (a pad's support height in a
    /// pad), the strips in parallel on the calling pool, or the shared pool from a thread outside
    /// the pools (round T2b): `with_surface` runs a query
    /// on the surface with the calling thread's scratch, from any thread, so it is the published
    /// surface (`SurfaceView`), read off the core. Each point's height is its own exact query, so
    /// the result is the same whatever the threads and their order. One buffer of the strips'
    /// slices a call; `O(points)` queries, each `O(K)` for the seams near it.
    pub(crate) fn drape<W>(&mut self, with_surface: &W)
    where
        W: Fn(&mut dyn FnMut(&GradedSurface<'_>, &mut QueryScratch)) + Sync,
    {
        drape_pieces(&mut self.points, &self.starts, with_surface);
    }
}

// Lays `points` on the graded ground in pieces starting at `starts` (a strip, or one polygon's
// fill), the pieces in parallel on the calling pool, or the shared pool from a thread outside
// the pools: each point's height is its own exact query, so the result is the same whatever the
// threads. One buffer of the pieces' slices a call; `O(points)` queries.
pub(super) fn drape_pieces<W>(points: &mut [[f64; 3]], starts: &[u32], with_surface: &W)
where
    W: Fn(&mut dyn FnMut(&GradedSurface<'_>, &mut QueryScratch)) + Sync,
{
    let total = points.len();
    let mut pieces = Vec::with_capacity(starts.len());
    let mut rest = points;
    for index in 0..starts.len() {
        let end = starts.get(index + 1).map_or(total, |&e| e as usize);
        let (piece, tail) = rest.split_at_mut(end - starts[index] as usize);
        pieces.push(piece);
        rest = tail;
    }
    // inline on the pool a caller already runs on (the background pool's job), else the shared
    // pool
    crate::thread_pools::install(|| {
        pieces.into_par_iter().for_each(|piece| {
            with_surface(&mut |surface, scratch| drape_strip(piece, surface, scratch));
        });
    });
}

// Lays one strip's points on the graded ground: one gather of the surface about the strip, then
// each point's exact query (`GradedSurface::ground_height_near`), which answers a point outside
// the gather by its own preparation, so the value is the same with any gather. `O(points)`
// queries.
fn drape_strip(strip: &mut [[f64; 3]], surface: &GradedSurface<'_>, scratch: &mut QueryScratch) {
    let (lo, hi) = strip
        .iter()
        .fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| {
            (
                [lo[0].min(p[0]), lo[1].min(p[2])],
                [hi[0].max(p[0]), hi[1].max(p[2])],
            )
        });
    let centre = [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5];
    // the slack covers the rounding of the reach; a point outside the gather is still
    // answered exactly, by its own query
    let reach = (hi[0] - lo[0]).max(hi[1] - lo[1]) * 0.5 + 0.01;
    surface.gather_near(centre[0], centre[1], reach, scratch);
    for p in strip.iter_mut() {
        p[1] = surface.ground_height_near(p[0], p[2], scratch);
    }
}

/// The box holding every outline chunk `chunk` draws, world millimetres
/// `[min_x, min_z, max_x, max_z]`: its painted blocks' outlines (their free parcels lie inside)
/// its built parcels' polygons and its curb lines of open land kept empty; `None` when it draws
/// none. Reads the keys [`parcels_revision`] left in `scratch`, so call it after that. `O(k v +
/// b)` for the outline vertices of its `k` blocks and the `b` points of its built parcels and
/// curb lines.
pub(crate) fn outline_box(book: &ParcelBook, scratch: &ChunkParcels) -> Option<[i64; 4]> {
    let store = book.store();
    let kept = (scratch.kept.iter()).filter_map(|&(key, _)| store.block(key));
    let blocks = (scratch.keys.iter().filter_map(|&key| book.block(key)).chain(kept))
        .flat_map(|block| {
            let origin = block.origin;
            (block.input.outline.iter()).map(move |p| [p[0] + origin[0], p[1] + origin[1]])
        });
    let built = (scratch.found.iter())
        .filter_map(|&id| book.built().get(id))
        .flat_map(|record| record.polygon.iter().copied());
    let open = (scratch.open.iter())
        .flat_map(|(_, lines)| lines.iter().flat_map(|(_, points)| points.iter().copied()));
    blocks.chain(built).chain(open).fold(None, |held, p| {
        let [x0, z0, x1, z1] = held.unwrap_or([p[0], p[1], p[0], p[1]]);
        Some([x0.min(p[0]), z0.min(p[1]), x1.max(p[0]), z1.max(p[1])])
    })
}

/// The ground revision of outlines in `bounds` (as [`outline_box`] gives it): the latest source
/// height change of the 512 m regions it meets (`TerrainSystem::height_revision_for_chunk`, whose
/// regions are the render chunks and whose edits mark their neighbours within 96 m), so a
/// terrain edit moves it only where it can move an outline's ground; 0 for none. Read from the
/// same heightmap the heights are, so the two agree. `O(regions met)`.
pub(crate) fn ground_revision(terrain: &TerrainSystem, bounds: Option<[i64; 4]>) -> u64 {
    let Some([x0, z0, x1, z1]) = bounds else {
        return 0;
    };
    let region = |mm: i64| mm.div_euclid(CHUNK_MM) as i32;
    let mut revision = 0;
    for rz in region(z0)..=region(z1) {
        for rx in region(x0)..=region(x1) {
            revision = revision.max(terrain.height_revision_for_chunk((rx, rz)));
        }
    }
    revision
}

/// A chunk's outlines planned under the core (round T2b): its parcels, their strips with no
/// height yet, their revision and the box their ground is read in. Nothing of it borrows the
/// core or the book, so the heights are laid after the core is released.
pub(crate) struct OutlinePlan {
    /// The parcels the chunk draws.
    pub(crate) parcels: ChunkParcels,
    /// Their outlines, heights unset until [`Self::lay`].
    pub(crate) strips: OutlineStrips,
    /// The chunk's parcels' revision ([`parcels_revision`]).
    pub(crate) revision: u64,
    /// The box of their ground ([`outline_box`]).
    pub(crate) bounds: Option<[i64; 4]>,
}

impl OutlinePlan {
    /// The plan of chunk `chunk` from an adopted book: [`parcels_in_chunk`], the strips,
    /// [`parcels_revision`] and [`outline_box`]. `O(k (log B + v) + P + L / 8 m)` for the chunk's
    /// `k` blocks of `v` outline vertices, its `P` points and outline length `L`; no height read.
    pub(crate) fn of(book: &ParcelBook, chunk: [i32; 2]) -> Self {
        let mut parcels = ChunkParcels::default();
        let mut strips = OutlineStrips::default();
        parcels_in_chunk(book, chunk, &mut parcels);
        strips.fill(&parcels);
        let revision = parcels_revision(book, chunk, &mut parcels);
        let bounds = outline_box(book, &parcels);
        Self {
            parcels,
            strips,
            revision,
            bounds,
        }
    }

    /// Lays the strips on the published surface of `queries` (which must hold one) in parallel
    /// on the calling pool ([`OutlineStrips::drape`]) and makes their mesh, `lift` metres up.
    /// `O(points)` graded queries, off the core.
    pub(crate) fn lay(&mut self, queries: &FrameQueries, lift: f64) -> OutlineMesh {
        let surface = (queries.surface.as_deref()).expect("a published surface");
        let with_surface =
            |query: &mut dyn FnMut(&GradedSurface<'_>, &mut QueryScratch)| {
                surface.with_graded_surface(|ground, scratch| query(ground, scratch))
            };
        self.strips.drape(&with_surface);
        // the zoned free parcels' fills (round V1), triangulated here, off the core
        let mut fills = fill::FillTriangles::default();
        fills.fill(&self.parcels);
        drape_pieces(&mut fills.points, &fills.starts, &with_surface);
        let mut mesh = OutlineMesh::default();
        mesh.fill(&self.strips, lift);
        mesh.fill_parcels(&fills, lift);
        mesh
    }
}

/// Lines on the ground (world millimetres, each in its look: the zoning drag's stretch and its
/// snap marks, the hover's run and parcel) laid on the published surface of `queries`, `lift`
/// metres up, as the outlines' triangle list; empty without lines or before the first
/// publication. `O(L / 8 m)` graded queries, off the core.
pub(crate) fn curb_mesh(
    lines: &[(&[Point], OutlineLook)],
    queries: &FrameQueries,
    lift: f64,
) -> OutlineMesh {
    let mut mesh = OutlineMesh::default();
    let Some(surface) = queries.surface.as_deref() else {
        return mesh;
    };
    if lines.is_empty() {
        return mesh;
    }
    let mut strips = OutlineStrips::default();
    strips.fill_lines(lines);
    strips.drape(&|query| surface.with_graded_surface(|ground, scratch| query(ground, scratch)));
    mesh.fill(&strips, lift);
    mesh
}

/// [`ground_revision`] on the heightmap of the published surface of `queries`; 0 before the
/// first publication. `O(regions met)`.
pub(crate) fn published_ground_revision(queries: &FrameQueries, bounds: Option<[i64; 4]>) -> u64 {
    (queries.surface.as_deref()).map_or(0, |surface| ground_revision(surface.terrain(), bounds))
}

/// Outline strips as a triangle list for `parcel_line_depth.gdshader` (the road tool's lines with
/// the parcel system's bands, depth-tested): four vertices a segment with the layout of
/// `parcel_line.gdshaderinc` (UV and UV2.x the segment's other end, UV2.y the side's sign times
/// the station in metres plus one, CUSTOM0.x the look, plus a half at the segment's far end, so a
/// band can lie on one side of its line) and six indices, two triangles; and the zoned free
/// parcels' fills (round V1) as a second triangle list for `parcel_fill.gdshader`, CUSTOM0.x
/// each vertex's land use id. Each point lifted `lift` metres. Buffers reused; uploaded as they
/// are.
#[derive(Default)]
pub(crate) struct OutlineMesh {
    /// Positions.
    pub(crate) vertices: Vec<[f32; 3]>,
    /// The other end's x and y.
    pub(crate) uv: Vec<[f32; 2]>,
    /// The other end's z, and the side times the station plus one.
    pub(crate) uv2: Vec<[f32; 2]>,
    /// The look.
    pub(crate) custom0: Vec<f32>,
    /// Two triangles a segment.
    pub(crate) indices: Vec<i32>,
    /// The fills' positions.
    pub(crate) fill_vertices: Vec<[f32; 3]>,
    /// Each fill vertex's land use id (1 to 7), plus [`FILL_PREVIEW`] for a parcel of the
    /// hover's preview.
    pub(crate) fill_custom0: Vec<f32>,
    /// Three a fill triangle, counter-clockwise seen from above.
    pub(crate) fill_indices: Vec<i32>,
}

impl OutlineMesh {
    /// The mesh of `strips`. `O(points)`.
    pub(crate) fn fill(&mut self, strips: &OutlineStrips, lift: f64) {
        self.vertices.clear();
        self.uv.clear();
        self.uv2.clear();
        self.custom0.clear();
        self.indices.clear();
        let at = |p: [f64; 3]| [p[0] as f32, (p[1] + lift) as f32, p[2] as f32];
        // the far end's corners carry the look plus a half (`FAR_END`)
        for index in 0..strips.starts.len() {
            // the shader's palette holds `LOOK_COUNT` looks: none is read past it
            debug_assert!(strips.looks[index].number() < LOOK_COUNT);
            let look = f32::from(strips.looks[index].number());
            let mut station = 0.0;
            for pair in strips.strip(index).windows(2) {
                let (a, b) = (at(pair[0]), at(pair[1]));
                let length = (pair[1][0] - pair[0][0]).hypot(pair[1][2] - pair[0][2]) as f32;
                let base = self.vertices.len() as i32;
                // Each end twice, one vertex a side; the side's sign is taken from the start's
                // view, so it flips at the far end, whose other end points back
                // (`road_tool::draw::lines`): corners 0 and 2 lie on the left of a -> b, 1 and 3
                // on its right.
                for (point, other, side, s, end) in [
                    (a, b, 1.0, station, 0.0),
                    (a, b, -1.0, station, 0.0),
                    (b, a, -1.0, station + length, FAR_END),
                    (b, a, 1.0, station + length, FAR_END),
                ] {
                    self.vertices.push(point);
                    self.uv.push([other[0], other[1]]);
                    self.uv2.push([other[2], side * (s + 1.0)]);
                    self.custom0.push(look + end);
                }
                self.indices
                    .extend([base, base + 1, base + 3, base, base + 3, base + 2]);
                station += length;
            }
        }
    }

    /// The fills of `fills` (heights laid), `lift` metres up: positions, land uses and
    /// indices as they are. `O(vertices)`.
    pub(crate) fn fill_parcels(&mut self, fills: &fill::FillTriangles, lift: f64) {
        self.fill_vertices.clear();
        self.fill_custom0.clear();
        self.fill_indices.clear();
        (self.fill_vertices)
            .extend((fills.points.iter()).map(|p| [p[0] as f32, (p[1] + lift) as f32, p[2] as f32]));
        self.fill_custom0.extend(fills.land_uses.iter().map(|&u| f32::from(u)));
        self.fill_indices.extend(fills.indices.iter().map(|&i| i as i32));
    }
}

/// What a segment's far-end corners add to their look in [`OutlineMesh::custom0`]: the shader
/// reads the look as the whole part and the end from the half, so a band laid on one side of its
/// line knows which side is the line's left at both ends.
pub(crate) const FAR_END: f32 = 0.5;

pub(crate) mod fill;
mod open_kept;
#[cfg(test)]
pub(crate) use open_kept::piece_key as open_side_key;
pub(crate) mod rest;
#[cfg(test)]
mod tests;
