// SPDX-License-Identifier: GPL-3.0-or-later

//! What the ground draws of the parcel system (`PARCEL-09` part 2, `PARCEL-11`; `docs/parcels.md`
//! sections 18.5, 19.7 and 19.15): the paint per 512 m chunk as one byte a 2 m texel, a gesture's
//! preview over it, the free and built parcels of a chunk as polygons, and their outlines as the
//! road tool's line quads. Rendering data only: nothing here writes the book or the raster.
//!
//! **Chunks.** A chunk is the render chunk the zoning ground mask uses: chunk `(x, z)` is the
//! square from `512 (x, z)` metres, `(0, 0)` at the world's centre, so the paint and the cell
//! masks share the shader's chunk table bounds and the streaming core's ring. Its mask texel
//! `(u, v)` is the raster texel that holds the centre of the 2 m square from
//! `512 (x, z) + 2 (u, v)` metres: on the game's worlds, whose smallest corner is a multiple of
//! 512 m, a chunk is one world cell of the raster and its mask is that cell's values, byte for
//! byte.
//!
//! **Revisions.** A chunk's paint revision is a hash of its 65,536 values (0 for a chunk with
//! none), its parcels' revision a hash of what names them (block keys and origins, free parcel
//! keys and land uses, built parcel ids). Nothing is kept between calls: the bridge reads the
//! book's counters first ([`draw_epochs`]) and asks for revisions only when they moved, so with
//! nothing changed no chunk is read and no mask built.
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
//! **The parcels of the land being painted** (round X1, [`rest`]): when the pointer rests during a
//! gesture, the blocks it touches are cut as its commit will cut them, off the core, and each
//! render chunk that draws one is laid whole in place of its standing outlines.

use crate::nodes::sim::core::FrameQueries;
use crate::simulation::parcels::blocks::WorldFrame;
use crate::simulation::parcels::book::{FreeBlock, ParcelBook};
use crate::simulation::parcels::paint::{
    CHUNK_TEXELS, ChunkKey, PAINT_VALUES, PaintRaster, TEXEL_MM, chunk_of,
};
use crate::simulation::parcels::types::Point;
use crate::simulation::terrain::TerrainSystem;
use crate::simulation::terrain::graded::{GradedSurface, QueryScratch};
use rayon::prelude::*;
use std::hash::{BuildHasher, Hasher};

/// Texels along one side of a chunk's mask.
pub(crate) const MASK_SIDE: usize = CHUNK_TEXELS as usize;
/// Bytes of one chunk's mask: one paint code a texel, row by row (`v * 256 + u`).
pub(crate) const MASK_BYTES: usize = MASK_SIDE * MASK_SIDE;
/// Set on a mask byte that a gesture's preview changes: the shader draws `code | PREVIEW_BIT`
/// in the preview's look of `code`.
pub(crate) const PREVIEW_BIT: u8 = 0x10;
/// Entries of the palette: a committed and a previewed look for each of the 16 codes four bits
/// hold (12 are paint values).
pub(crate) const PALETTE_ENTRIES: usize = 32;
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

/// The visual choices of the paint's tint (`docs/parcels.md` 19.15): its opacity committed and
/// in a preview, and the colour of a preview that erases. Each value's colour is the palette's
/// (the land use's zoning profile, as `paint_values` gives it).
const PAINT_ALPHA: f32 = 0.30;
const PREVIEW_ALPHA: f32 = 0.50;
const ERASE_PREVIEW: [f32; 4] = [0.92, 0.92, 0.92, 0.40];

/// The bridge's change gates: the book's counters as numbers that move whenever the paint, or
/// the parcels drawn, may have changed. `[world, texels of the zoned-land raster written]` gate
/// the paint (round F2: the raster is derived from the parcels, `docs/parcels.md` 20.8),
/// `[world, cuts and drops, next built id, built count]` the parcels; `world` is the core's
/// world generation, which a load or a new world advances. `O(1)`.
pub(crate) fn draw_epochs(book: &ParcelBook, world: u64) -> [u64; 5] {
    let free = book.free_counters();
    [
        world,
        free.texels_written,
        free.cuts + free.dropped,
        book.built().next_id(),
        book.built().len() as u64,
    ]
}

/// The paint of chunk `chunk` into `out` (65,536 codes, row by row): returns the count of
/// texels that are not "none", and leaves `out` untouched and returns 0 when no raster chunk
/// under it holds paint. `O(65,536 + 256 c log C)` for the `c` (one to four) raster chunks it
/// lies on; nothing for a chunk with no paint but the `c` lookups.
pub(crate) fn paint_mask(raster: &PaintRaster, chunk: [i32; 2], out: &mut [u8; MASK_BYTES]) -> u32 {
    let first = first_texel(raster.world(), chunk);
    if raster_chunks(first).all(|key| raster.painted_in(key) == 0) {
        return 0;
    }
    out.fill(0);
    let mut painted = 0;
    for v in 0..MASK_SIDE as i32 {
        let row = &mut out[v as usize * MASK_SIDE..(v as usize + 1) * MASK_SIDE];
        raster.scan_row(
            first[1] + v,
            first[0],
            first[0] + MASK_SIDE as i32 - 1,
            |t, p| {
                let code = p.code();
                row[(t[0] - first[0]) as usize] = code;
                painted += u32::from(code != 0);
            },
        );
    }
    painted
}

/// Chunk `chunk`'s paint revision: 0 when it holds no paint, else a hash of its codes (never
/// 0). `scratch` takes the mask. The cost of [`paint_mask`] and a hash of 64 KiB.
pub(crate) fn paint_revision(
    raster: &PaintRaster,
    chunk: [i32; 2],
    scratch: &mut [u8; MASK_BYTES],
) -> u64 {
    if paint_mask(raster, chunk, scratch) == 0 {
        return 0;
    }
    mask_revision(scratch)
}

/// The revision of a mask that holds paint: a hash of its codes, never 0. `O(64 KiB)`.
pub(crate) fn mask_revision(mask: &[u8; MASK_BYTES]) -> u64 {
    let mut h = revision_hasher();
    h.write(&mask[..]);
    h.finish() | 1
}

/// A gesture's preview over the committed paint (`docs/parcels.md` 19.7, the shape of
/// `paint_begin` and `paint_move`): `cells` holds per raster chunk `[x, z, first, count]`,
/// `texels` each changed texel's index in its raster chunk (`j * 256 + i`) and `values` the code
/// the commit writes there. Puts into `out`, ascending by chunk, every render chunk a change
/// lies in with its mask: the committed codes, and each changed texel's new code with
/// [`PREVIEW_BIT`]. Malformed input (a run past the arrays, a code above 15) is skipped.
/// `O(m (65,536 + 256 c log C) + k log m)` for the `k` changes in `m` render chunks.
pub(crate) fn preview_masks(
    raster: &PaintRaster,
    cells: &[i32],
    texels: &[i32],
    values: &[u8],
    out: &mut Vec<([i32; 2], Box<[u8; MASK_BYTES]>)>,
) {
    out.clear();
    let world = *raster.world();
    for run in cells.as_chunks::<4>().0 {
        let [cx, cz, first, count] = *run;
        let (Ok(first), Ok(count)) = (usize::try_from(first), usize::try_from(count)) else {
            continue;
        };
        let (Some(indices), Some(codes)) = (
            texels.get(first..first + count),
            values.get(first..first + count),
        ) else {
            continue;
        };
        for (&index, &code) in indices.iter().zip(codes) {
            if !(0..MASK_BYTES as i32).contains(&index) || code >= PREVIEW_BIT {
                continue;
            }
            let t = [
                cx * CHUNK_TEXELS + index % CHUNK_TEXELS,
                cz * CHUNK_TEXELS + index / CHUNK_TEXELS,
            ];
            let centre = raster.centre(t);
            let chunk = [
                centre[0].div_euclid(CHUNK_MM) as i32,
                centre[1].div_euclid(CHUNK_MM) as i32,
            ];
            let slot = match out.binary_search_by(|(at, _)| at.cmp(&chunk)) {
                Ok(slot) => slot,
                Err(slot) => {
                    let mut mask = Box::new([0u8; MASK_BYTES]);
                    paint_mask(raster, chunk, &mut mask);
                    out.insert(slot, (chunk, mask));
                    slot
                }
            };
            let start = first_texel(&world, chunk);
            let (u, v) = ((t[0] - start[0]) as usize, (t[1] - start[1]) as usize);
            out[slot].1[v * MASK_SIDE + u] = code | PREVIEW_BIT;
        }
    }
}

/// The palette the shader reads a mask byte's look from: [`PALETTE_ENTRIES`] RGBA8 entries,
/// linear light, alpha the tint's opacity. Entry `c` is code `c` committed, entry
/// `16 + c` the same code in a preview; "none" committed is clear. `colours` are the twelve
/// values' colours in code order, sRGB (as `paint_values` gives them). `O(1)`.
pub(crate) fn palette(colours: &[[f32; 3]; PAINT_VALUES]) -> [u8; PALETTE_ENTRIES * 4] {
    let mut out = [0u8; PALETTE_ENTRIES * 4];
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let mut put = |entry: usize, [r, g, b]: [f32; 3], alpha: f32| {
        out[entry * 4..entry * 4 + 4].copy_from_slice(&[
            byte(linear(r)),
            byte(linear(g)),
            byte(linear(b)),
            byte(alpha),
        ]);
    };
    for (code, &colour) in colours.iter().enumerate().skip(1) {
        put(code, colour, PAINT_ALPHA);
        put(PREVIEW_BIT as usize + code, colour, PREVIEW_ALPHA);
    }
    let [r, g, b, a] = ERASE_PREVIEW;
    put(PREVIEW_BIT as usize, [r, g, b], a);
    out
}

// sRGB to linear light, as the cell overlay's colours are converted (`cell_zoning_api.rs`).
fn linear(v: f32) -> f32 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

// The raster texel that holds the centre of chunk `chunk`'s first mask texel; mask texel
// `(u, v)` is then raster texel `first + (u, v)`, since the centres step by one texel.
fn first_texel(world: &WorldFrame, chunk: [i32; 2]) -> [i32; 2] {
    let axis = |c: usize| {
        let centre = i64::from(chunk[c]) * CHUNK_MM + TEXEL_MM / 2;
        (centre - world.origin[c]).div_euclid(TEXEL_MM) as i32
    };
    [axis(0), axis(1)]
}

// The raster chunks a chunk's mask reads, from its first texel: one on the game's worlds, up to
// four where the world's corner is not on the 512 m lattice.
fn raster_chunks(first: [i32; 2]) -> impl Iterator<Item = ChunkKey> {
    let side = MASK_SIDE as i32 - 1;
    let (lo, hi) = (
        chunk_of(first),
        chunk_of([first[0] + side, first[1] + side]),
    );
    (lo.0..=hi.0).flat_map(move |i| (lo.1..=hi.1).map(move |j| (i, j)))
}

/// How a parcel's outline is drawn: the look's number picks its colour and width in the outline
/// material's palette (`parcel_outlines.gd`, `LOOKS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OutlineLook {
    /// A free parcel zoned with a land use.
    Free = 0,
    /// A free parcel whose building rectangle's centre is on no land use: not zoned.
    FreeUnzoned = 1,
    /// A built parcel (quiet).
    Built = 2,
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
    /// Each polygon's land use id (1 to 9), or 0: a free parcel not zoned.
    pub(crate) land_uses: Vec<u8>,
    /// Each painted block drawn, by ascending key, with its first polygon; its polygons run to
    /// the next block's first, or to [`Self::built_first`] (`parcels_in_chunk` only).
    pub(crate) blocks: Vec<(u64, u32)>,
    /// The first built parcel's polygon (`parcels_in_chunk` only).
    pub(crate) built_first: u32,
    // scratch: the painted blocks or built parcels found
    found: Vec<u64>,
    keys: Vec<u64>,
}

impl ChunkParcels {
    fn clear(&mut self) {
        self.points.clear();
        self.starts.clear();
        self.looks.clear();
        self.land_uses.clear();
        self.blocks.clear();
        self.built_first = 0;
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
    let store = book.store();
    parcels.keys.retain(|&key| {
        store.block(key).is_some_and(|block| {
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
    let keys = std::mem::take(&mut out.keys);
    for &key in &keys {
        let (Some(block), Some(entry)) = (book.store().block(key), book.free_block(key)) else {
            continue;
        };
        out.blocks.push((key, out.starts.len() as u32));
        push_free_parcels(out, block.origin, entry);
    }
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
/// and its built parcels' ids (a built parcel's polygon never changes under its id), land uses
/// and generations. `scratch` takes the keys found. Adopt first. `O(c k log B + p)` for the
/// `p` parcels: no polygon is read.
pub(crate) fn parcels_revision(
    book: &ParcelBook,
    chunk: [i32; 2],
    scratch: &mut ChunkParcels,
) -> u64 {
    owned_blocks(book, chunk, scratch);
    owned_built(book, chunk, scratch);
    if scratch.keys.is_empty() && scratch.found.is_empty() {
        return 0;
    }
    let mut h = revision_hasher();
    for &key in &scratch.keys {
        let (Some(block), Some(entry)) = (book.store().block(key), book.free_block(key)) else {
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
        let total = self.points.len();
        let mut strips = Vec::with_capacity(self.starts.len());
        let mut rest = self.points.as_mut_slice();
        for index in 0..self.starts.len() {
            let end = self.starts.get(index + 1).map_or(total, |&e| e as usize);
            let (strip, tail) = rest.split_at_mut(end - self.starts[index] as usize);
            strips.push(strip);
            rest = tail;
        }
        // inline on the pool a caller already runs on (the background pool's job), else the
        // shared pool
        crate::thread_pools::install(|| {
            strips.into_par_iter().for_each(|strip| {
                with_surface(&mut |surface, scratch| drape_strip(strip, surface, scratch));
            });
        });
    }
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
/// and its built parcels' polygons; `None` when it draws none. Reads the keys
/// [`parcels_revision`] left in `scratch`, so call it after that. `O(k v + b)` for the outline
/// vertices of its `k` blocks and the `b` points of its built parcels.
pub(crate) fn outline_box(book: &ParcelBook, scratch: &ChunkParcels) -> Option<[i64; 4]> {
    let store = book.store();
    let blocks = (scratch.keys.iter())
        .filter_map(|&key| store.block(key))
        .flat_map(|block| {
            let origin = block.origin;
            (block.input.outline.iter()).map(move |p| [p[0] + origin[0], p[1] + origin[1]])
        });
    let built = (scratch.found.iter())
        .filter_map(|&id| book.built().get(id))
        .flat_map(|record| record.polygon.iter().copied());
    blocks.chain(built).fold(None, |held, p| {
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
        self.strips
            .drape(&|query| surface.with_graded_surface(|ground, scratch| query(ground, scratch)));
        let mut mesh = OutlineMesh::default();
        mesh.fill(&self.strips, lift);
        mesh
    }
}

/// [`ground_revision`] on the heightmap of the published surface of `queries`; 0 before the
/// first publication. `O(regions met)`.
pub(crate) fn published_ground_revision(queries: &FrameQueries, bounds: Option<[i64; 4]>) -> u64 {
    (queries.surface.as_deref()).map_or(0, |surface| ground_revision(surface.terrain(), bounds))
}

/// Outline strips as a triangle list for `road_tool_line_depth.gdshader` (the road tool's lines,
/// a constant width on screen, depth-tested): four vertices a segment with the layout of
/// `road_tool_line.gdshaderinc` (UV and UV2.x the segment's other end, UV2.y the side's sign
/// times the station in metres plus one, CUSTOM0.x the look) and six indices, two triangles. Each
/// point lifted `lift` metres. Buffers reused; uploaded as they are.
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
        for index in 0..strips.starts.len() {
            let look = strips.looks[index] as u8 as f32;
            let mut station = 0.0;
            for pair in strips.strip(index).windows(2) {
                let (a, b) = (at(pair[0]), at(pair[1]));
                let length = (pair[1][0] - pair[0][0]).hypot(pair[1][2] - pair[0][2]) as f32;
                let base = self.vertices.len() as i32;
                // Each end twice, one vertex a side; the side's sign is taken from the start's
                // view, so it flips at the far end, whose other end points back
                // (`road_tool::draw::lines`): corners 0 and 2 lie on the left of a -> b, 1 and 3
                // on its right.
                for (point, other, side, s) in [
                    (a, b, 1.0, station),
                    (a, b, -1.0, station),
                    (b, a, -1.0, station + length),
                    (b, a, 1.0, station + length),
                ] {
                    self.vertices.push(point);
                    self.uv.push([other[0], other[1]]);
                    self.uv2.push([other[2], side * (s + 1.0)]);
                    self.custom0.push(look);
                }
                self.indices
                    .extend([base, base + 1, base + 3, base, base + 3, base + 2]);
                station += length;
            }
        }
    }
}

pub(crate) mod rest;
#[cfg(test)]
mod tests;
