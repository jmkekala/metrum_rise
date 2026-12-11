// SPDX-License-Identifier: GPL-3.0-or-later

//! The parcels of the land being zoned, live during the drag (`PARCEL-09`, round F3;
//! `docs/parcels.md` sections 20.6 and 20.16): the blocks the drag's lines can zone, cut as the
//! commit of the same lines will cut them, drawn in place of the standing outlines of those
//! blocks. Round X1 built it for the paint's texels at rest; round F3 feeds it the drag's lines
//! at every move.
//!
//! **Under the core** ([`RestCopy::of`]) only copies are made, once a press: the blocks of the
//! store whose bounding boxes meet the drag's area (the box of every line the drag can write,
//! grown by the tolerance `T`), the frontage lines, the built parcels and taken land that meet
//! those blocks' box ([`BuiltParcels::near`]) and, for each render chunk that draws one of the
//! blocks, its standing parcels by block ([`parcels_in_chunk`]). No match, no cut.
//!
//! [`BuiltParcels::near`]: crate::simulation::parcels::book::BuiltParcels::near
//!
//! **Off the core** the built land is indexed once ([`RestCopy::index`]) and each move's lines
//! are cut ([`RestPlan::cut`]): a copy of the lines takes the gesture's lines under the ids the
//! commit will give them, and every copied block whose box meets a gesture line's box grown by
//! `T` (the blocks a line step matches again, `book/lines.rs`, `blocks_near`) is cut from
//! nothing ([`entry_from_nothing`]), in parallel. Each render chunk that draws a touched block
//! then gets its whole parcel list in [`parcels_in_chunk`]'s order, the touched blocks' parcels
//! in place of their standing ones, so it equals that chunk's list after the commit, polygon for
//! polygon, and its outlines are laid as the standing ones are.
//!
//! **The hover's preview** (round F8) is the same cut of a Block click's lines
//! ([`RestPlan::cut_hover`]), with each zoned free parcel that the click adds or changes (none
//! of its block's standing parcels has its polygon and land use) in [`OutlineLook::FreePreview`],
//! so it is drawn quieter than standing zoning; the drag's preview keeps the standing looks.

use super::push_free_parcels;
use super::{
    CHUNK_MM, ChunkParcels, OutlineLook, OutlineMesh, OutlinePlan, OutlineStrips, parcels_in_chunk,
};
use crate::nodes::sim::core::FrameQueries;
use crate::simulation::parcels::blocks::{
    BlockLand, CurbCopy, OpenBlocks, RoadBlock, WORLD_CELL_MM, WorldFrame, ZONED_BLOCK_BOUND_MM,
    ZONED_EDIT_REACH_MM, ZonedEdit,
};
use crate::simulation::parcels::book::free::entry_from_nothing;
use crate::simulation::parcels::book::{BuiltParcels, FreeBlock, NearBuilt, ParcelBook};
use crate::nodes::sim::paint::zoned_curbs;
use crate::simulation::parcels::frontage::{
    BlockZoning, FrontageLines, LINE_TOLERANCE_MM, LineValue, MatchCounters, match_block,
};
use crate::simulation::parcels::types::Block;
use crate::simulation::parcels::types::Point;
use rayon::prelude::*;
use std::collections::BTreeMap;

/// What the drag copies under the core at its press: nothing of it borrows the core or the book.
pub(crate) struct RestCopy {
    world: WorldFrame,
    // the store's blocks whose boxes meet the drag's area, by key: its closed blocks, cut as the
    // commit cuts them, and its blocks of large land, the curb whose keep-empty pieces they draw
    blocks: BTreeMap<u64, RoadBlock>,
    // the frontage lines, copied
    lines: FrontageLines,
    // the built parcels and taken land that meet the copied land's box, not yet indexed
    built: NearBuilt,
    // the standing parcels of each render chunk that draws one of those blocks or may draw a
    // zoned block of open land the window makes or drops, ascending
    standing: Vec<([i32; 2], ChunkParcels)>,
    // what the window rule reads of the store and the standing open entries round the area
    open: OpenCopy,
}

// The window rule's reads round the drag's area, copied at the press (section 20.32, round
// U2b): the store's curb and rings, the open entries listed there.
#[derive(Clone)]
struct OpenCopy {
    curb: CurbCopy,
    entries: OpenBlocks,
    // the store's update count at the press: the copied curb is the store's while it holds
    store_updates: u64,
}

/// The copy with its built land indexed off the core: what each move's cut reads.
pub(crate) struct RestPlan {
    world: WorldFrame,
    blocks: BTreeMap<u64, RoadBlock>,
    lines: FrontageLines,
    built: BuiltParcels,
    standing: Vec<([i32; 2], ChunkParcels)>,
    open: OpenCopy,
}

// How far past the drag's area (grown by the window's reach `G`) the window rule can read
// (section 20.32, "As built: round U2a", steps 1 to 5): the window grows within rule 7's
// bound and two world cells of the edit's region, its ground reads the curb of the cells within
// three of it. The copy holds that much, so the preview's window is the commit's.
const WINDOW_READS_MM: i64 = ZONED_BLOCK_BOUND_MM + 5 * WORLD_CELL_MM;

// How far past the edit's region a block the window makes or drops can own its render chunk:
// within rule 7's bound and the fall-back's cells round the region.
const WINDOW_OWNERS_MM: i64 = ZONED_BLOCK_BOUND_MM + 3 * WORLD_CELL_MM;

fn grown(b: [i64; 4], by: i64) -> [i64; 4] {
    [b[0] - by, b[1] - by, b[2] + by, b[3] + by]
}

/// One render chunk's parcels with the touched blocks cut as the commit will cut them.
pub(crate) struct RestChunk {
    /// The render chunk (`x`, `z`, 512 m from the world's centre).
    pub(crate) chunk: [i32; 2],
    /// Its whole parcel list, as [`parcels_in_chunk`] will give it after the commit.
    pub(crate) parcels: ChunkParcels,
}

/// What [`RestPlan::cut`] gives: the render chunks that draw a touched block, ascending, and the
/// touched blocks' new entries by key (`None` for a block left with no land use zoned).
pub(crate) struct RestCut {
    /// The chunks to draw in place of the standing ones.
    pub(crate) chunks: Vec<RestChunk>,
    /// The touched blocks and their entries as the commit will make them.
    pub(crate) entries: BTreeMap<u64, Option<FreeBlock>>,
}

/// A box `[least x, least z, greatest x, greatest z]` (world millimetres) holding `points`, grown
/// by the line tolerance `T` on every side: the box a line step reads blocks by. `None` for no
/// point. `O(n)`.
pub(crate) fn line_box(points: &[Point]) -> Option<[i64; 4]> {
    let first = points.first()?;
    let b = (points.iter()).fold([first[0], first[1], first[0], first[1]], |b, p| {
        [
            b[0].min(p[0]),
            b[1].min(p[1]),
            b[2].max(p[0]),
            b[3].max(p[1]),
        ]
    });
    let t = LINE_TOLERANCE_MM;
    Some([b[0] - t, b[1] - t, b[2] + t, b[3] + t])
}

/// Whether two boxes `[least x, least z, greatest x, greatest z]` meet, edges included.
pub(crate) fn boxes_meet(a: [i64; 4], b: [i64; 4]) -> bool {
    a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
}

impl RestCopy {
    /// The copies for the drag's previews over `area` (world millimetres, the box of every line
    /// the drag can write grown by `T`) from an adopted book; `None` when no block's box meets
    /// it. `O(c log B + k v + b + s)` for the `c` world cells of the area, the `k` blocks found
    /// with `v` outline vertices, the `b` polygons of built parcels and taken land copied, the
    /// plans of the `s` render chunks that draw those blocks ([`parcels_in_chunk`] each) and a
    /// copy of the lines; no match, no cut, no height.
    pub(crate) fn of(book: &ParcelBook, area: [i64; 4]) -> Option<RestCopy> {
        let world = *book.world();
        let store = book.store();
        let region = grown(area, ZONED_EDIT_REACH_MM);
        let mut blocks = BTreeMap::new();
        let mut keys = Vec::new();
        let (first, last) = (
            world.cell_of([area[0], area[1]]),
            world.cell_of([area[2], area[3]]),
        );
        for i in first.0..=last.0 {
            for j in first.1..=last.1 {
                store.blocks_in_chunk((i, j), &mut keys);
                for &key in &keys {
                    if let Some(block) = store.block(key)
                        && boxes_meet(block_box(block), area)
                    {
                        blocks.entry(key).or_insert_with(|| block.clone());
                    }
                }
            }
        }
        let union = (blocks.values()).map(block_box).reduce(|a, b| {
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]
        })?;
        let reads = grown(region, WINDOW_READS_MM);
        let union = [
            union[0].min(reads[0]),
            union[1].min(reads[1]),
            union[2].max(reads[2]),
            union[3].max(reads[3]),
        ];
        let built = book.built().near(&world, union);
        let open = OpenCopy {
            curb: store.curb_copy(reads),
            entries: book.open_blocks().copy_in(reads),
            store_updates: store.counters().updates,
        };
        let mut owners: Vec<[i32; 2]> = (blocks.values())
            .filter(|b| b.land == BlockLand::Closed)
            .map(owner_chunk)
            .collect();
        // the render chunks a zoned block of open land made or dropped can own
        let o = grown(region, WINDOW_OWNERS_MM);
        let chunk = |mm: i64| mm.div_euclid(CHUNK_MM) as i32;
        for i in chunk(o[0])..=chunk(o[2]) {
            for j in chunk(o[1])..=chunk(o[3]) {
                owners.push([i, j]);
            }
        }
        owners.sort_unstable();
        owners.dedup();
        let standing = (owners.into_iter())
            .map(|chunk| {
                let mut parcels = ChunkParcels::default();
                parcels_in_chunk(book, chunk, &mut parcels);
                (chunk, parcels)
            })
            .collect();
        Some(RestCopy {
            world,
            blocks,
            lines: book.lines().clone(),
            built,
            standing,
            open,
        })
    }

    /// The copy with its built land indexed, off the core. `O(b log b)`.
    pub(crate) fn index(self) -> RestPlan {
        RestPlan {
            built: self.built.index(&self.world),
            world: self.world,
            blocks: self.blocks,
            lines: self.lines,
            standing: self.standing,
            open: self.open,
        }
    }
}

impl RestPlan {
    /// The copied blocks, by key.
    pub(crate) fn blocks(&self) -> &BTreeMap<u64, RoadBlock> {
        &self.blocks
    }

    /// The store's update count when the copy was made: the copied curb of open land is the
    /// store's while the count holds ("the land changed under the drag", section 20.32).
    pub(crate) fn store_updates(&self) -> u64 {
        self.open.store_updates
    }

    /// Off the core: draws `new` (the gesture's lines, each a value and its points, world
    /// millimetres) into a copy of the lines under the ids the commit will give them, cuts from
    /// nothing every copied block whose box meets a new line's box grown by `T` in parallel on
    /// the calling pool (the shared pool from a thread outside the pools), then makes the parcel
    /// list of every render chunk that draws one of them. A line the set refuses draws nothing,
    /// as the commit refuses it. With no line, nothing is touched. `O(L)` for the copy of the `L`
    /// lines, a match and a cut per touched block, and `O(P)` for the chunks' points.
    pub(crate) fn cut(&self, new: &[(LineValue, Vec<Point>)]) -> RestCut {
        self.cut_marked(new, false)
    }

    /// [`Self::cut`] for the hover's preview (round F8): the same parcels, each zoned free one
    /// the lines add or change marked [`OutlineLook::FreePreview`] (module documentation), at
    /// `O(p q v)` more a touched block for its `p` new and `q` standing parcels of `v` vertices.
    pub(crate) fn cut_hover(&self, new: &[(LineValue, Vec<Point>)]) -> RestCut {
        self.cut_marked(new, true)
    }

    // The cut, its new zoned free parcels marked when `mark`. The store's closed blocks the
    // lines touch are cut from nothing, as today; its blocks of large land they touch keep the
    // keep-empty pieces of their curb; zoned open land is the window rule on the copies with the
    // gesture's lines as the edit (section 20.32, round U2b), its made and kept blocks cut from
    // nothing and its dropped ones gone: the commit's own call on the same reads.
    fn cut_marked(&self, new: &[(LineValue, Vec<Point>)], mark: bool) -> RestCut {
        let mut lines = self.lines.clone();
        let mut boxes = Vec::with_capacity(new.len());
        let mut drawn = Vec::with_capacity(new.len());
        for (value, points) in new {
            if lines.draw(*value, points.clone(), None).is_ok()
                && let Some(b) = line_box(points)
            {
                boxes.push(b);
                drawn.push(bounds(points));
            }
        }
        let touched: Vec<u64> = (self.blocks.iter())
            .filter(|(_, block)| {
                let b = block_box(block);
                boxes.iter().any(|&l| boxes_meet(l, b))
            })
            .map(|(&key, _)| key)
            .collect();
        let (lines, built, world) = (&lines, &self.built, &self.world);
        // the open land's window, on the copies
        let window = (!drawn.is_empty()).then(|| {
            let land = |b: [i64; 4]| built_land(built, world, b);
            let edit = ZonedEdit {
                boxes: drawn.clone(),
                ..ZonedEdit::default()
            };
            (self.open.curb).zoned_window(lines, &land, &self.open.entries, &edit)
        });
        let mut blocks: BTreeMap<u64, &RoadBlock> = BTreeMap::new();
        let mut work: Vec<(u64, &RoadBlock, bool)> = Vec::new();
        for &key in &touched {
            let block = &self.blocks[&key];
            blocks.insert(key, block);
            work.push((key, block, block.land == BlockLand::Closed));
        }
        let mut dropped = Vec::new();
        if let Some(done) = &window {
            for key in (done.drop.iter()).chain(&done.keep) {
                if let Some(entry) = self.open.entries.get(*key) {
                    blocks.insert(*key, &entry.block);
                }
            }
            for &key in &done.drop {
                dropped.push(key);
            }
            for &key in &done.keep {
                if let Some(entry) = self.open.entries.get(key) {
                    work.push((key, &entry.block, true));
                }
            }
            for made in &done.make {
                blocks.insert(made.block.input.key, &made.block);
                work.push((made.block.input.key, &made.block, true));
            }
        }
        let made: Vec<(u64, Option<FreeBlock>, Option<BlockZoning>)> =
            crate::thread_pools::install(|| {
                (work.par_iter())
                    .map(|&(key, block, cut)| {
                        let entry = if cut {
                            entry_from_nothing(lines, block, built, world)
                        } else {
                            None
                        };
                        // a block with no land use keeps its keep-empty frontage's curb lines;
                        // the store's block of large land draws those only
                        let kept = if entry.is_none() {
                            Block::new(&block.input)
                                .ok()
                                .map(|normal| {
                                    let mut z = match_block(
                                        block,
                                        &normal,
                                        lines,
                                        &mut MatchCounters::default(),
                                    );
                                    if !cut {
                                        for side in &mut z.sides {
                                            side.retain(|p| p.value == LineValue::KeepEmpty);
                                        }
                                    }
                                    z
                                })
                                .filter(|z| z.sides.iter().any(|s| !s.is_empty()))
                        } else {
                            None
                        };
                        (key, entry, kept)
                    })
                    .collect()
            });
        let mut entries = BTreeMap::new();
        for &key in &dropped {
            entries.insert(key, None);
        }
        // the touched blocks left with no entry but zoned frontage (kept empty): their curb
        // lines are drawn all the same (round F4)
        let mut kept = BTreeMap::new();
        for (key, entry, zoning) in made {
            entries.insert(key, entry);
            if let Some(zoning) = zoning {
                kept.insert(key, zoning);
            }
        }
        let mut chunks = Vec::new();
        for (chunk, standing) in &self.standing {
            let mine: Vec<u64> = (entries.keys().copied())
                .filter(|key| blocks.get(key).is_some_and(|b| owner_chunk(b) == *chunk))
                .collect();
            if mine.is_empty() {
                continue;
            }
            chunks.push(RestChunk {
                chunk: *chunk,
                parcels: merged(standing, &mine, &entries, &kept, &blocks, mark),
            });
        }
        RestCut { chunks, entries }
    }
}

// The built parcels' and taken land's polygons whose boxes meet `b`, by ascending id then owner:
// the built land the window rule reads (the book's own `land_meeting`, on the copy).
fn built_land(built: &BuiltParcels, world: &WorldFrame, b: [i64; 4]) -> Vec<Vec<Point>> {
    built.land_meeting(world, b)
}

// The box of `points`, world millimetres.
fn bounds(points: &[Point]) -> [i64; 4] {
    (points.iter()).fold([i64::MAX, i64::MAX, i64::MIN, i64::MIN], |b, p| {
        [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])]
    })
}

impl RestChunk {
    /// Lays the chunk's outlines on the published surface of `queries`, `lift` metres up, as a
    /// standing chunk's are laid ([`OutlinePlan::lay`]). `O(points)` graded queries, off the
    /// core.
    pub(crate) fn lay(self, queries: &FrameQueries, lift: f64) -> OutlineMesh {
        let mut strips = OutlineStrips::default();
        strips.fill(&self.parcels);
        let mut plan = OutlinePlan {
            parcels: self.parcels,
            strips,
            revision: 0,
            bounds: None,
        };
        plan.lay(queries, lift)
    }
}

// A chunk's parcel list after the commit: its standing painted blocks and the touched blocks it
// draws (`mine`), by ascending key, each touched one with its new entry's free parcels (none
// when the block is no longer zoned), the others as they stand; then its built parcels; then the
// curb lines the same way, a touched block's from its new entry's zoning or its kept zoning.
// With `mark`, a touched block's zoned free parcels that none of its standing parcels equals
// (polygon and land use) are marked [`OutlineLook::FreePreview`]. `O(P + k log k)` and the curb
// lines' points, and with `mark` `O(p q v)` a touched block.
fn merged(
    standing: &ChunkParcels,
    mine: &[u64],
    entries: &BTreeMap<u64, Option<FreeBlock>>,
    kept: &BTreeMap<u64, BlockZoning>,
    blocks: &BTreeMap<u64, &RoadBlock>,
    mark: bool,
) -> ChunkParcels {
    let mut out = ChunkParcels::default();
    let ends = |at: usize| {
        (standing.blocks.get(at + 1)).map_or(standing.built_first, |&(_, first)| first) as usize
    };
    let mut keys: Vec<u64> = (standing.blocks.iter().map(|&(key, _)| key))
        .chain(mine.iter().copied())
        .collect();
    keys.sort_unstable();
    keys.dedup();
    for key in keys {
        if mine.binary_search(&key).is_ok() {
            if let (Some(Some(entry)), Some(block)) = (entries.get(&key), blocks.get(&key)) {
                let first = out.starts.len();
                out.blocks.push((key, first as u32));
                push_free_parcels(&mut out, block.origin, entry);
                if mark {
                    let was = (standing.blocks.binary_search_by_key(&key, |&(k, _)| k))
                        .map_or(0..0, |at| standing.blocks[at].1 as usize..ends(at));
                    mark_new(&mut out, first, standing, was);
                }
            }
        } else if let Ok(at) = standing.blocks.binary_search_by_key(&key, |&(k, _)| k) {
            out.blocks.push((key, out.starts.len() as u32));
            copy_polygons(&mut out, standing, standing.blocks[at].1 as usize..ends(at));
        }
    }
    out.built_first = out.starts.len() as u32;
    copy_polygons(
        &mut out,
        standing,
        standing.built_first as usize..standing.starts.len(),
    );
    let curb_end = |at: usize| {
        (standing.curb_blocks.get(at + 1))
            .map_or(standing.curb_starts.len(), |&(_, first)| first as usize)
    };
    let mut keys: Vec<u64> = (standing.curb_blocks.iter().map(|&(key, _)| key))
        .chain(mine.iter().copied())
        .collect();
    keys.sort_unstable();
    keys.dedup();
    let mut curbs = Vec::new();
    for key in keys {
        let first = out.curb_starts.len() as u32;
        if mine.binary_search(&key).is_ok() {
            let zoning = match entries.get(&key) {
                Some(Some(entry)) => Some(&entry.zoning),
                _ => kept.get(&key),
            };
            if let (Some(zoning), Some(block)) = (zoning, blocks.get(&key)) {
                curbs.clear();
                zoned_curbs(block, key, zoning, &mut curbs);
                out.push_curbs(&curbs);
            }
        } else if let Ok(at) = standing.curb_blocks.binary_search_by_key(&key, |&(k, _)| k) {
            for index in standing.curb_blocks[at].1 as usize..curb_end(at) {
                out.curb_starts.push(out.curb_points.len() as u32);
                out.curb_points.extend_from_slice(standing.curb(index));
                out.curb_looks.push(standing.curb_looks[index]);
            }
        }
        if out.curb_starts.len() as u32 > first {
            out.curb_blocks.push((key, first));
        }
    }
    out
}

// The zoned free parcels of `out` from polygon `first` on that no polygon `was` of `standing`
// equals (points and land use): marked [`OutlineLook::FreePreview`]. `O(p q v)` for `p` and `q`
// polygons of `v` points; a pair differing in length or first point costs `O(1)`.
fn mark_new(
    out: &mut ChunkParcels,
    first: usize,
    standing: &ChunkParcels,
    was: std::ops::Range<usize>,
) {
    for index in first..out.starts.len() {
        if out.looks[index] != OutlineLook::Free {
            continue;
        }
        let polygon = out.polygon(index);
        let stands = was.clone().any(|j| {
            standing.land_uses[j] == out.land_uses[index] && standing.polygon(j) == polygon
        });
        if !stands {
            out.looks[index] = OutlineLook::FreePreview;
        }
    }
}

// Polygons `range` of `from`, with their looks and land uses, appended to `out`.
fn copy_polygons(out: &mut ChunkParcels, from: &ChunkParcels, range: std::ops::Range<usize>) {
    for index in range {
        out.starts.push(out.points.len() as u32);
        out.points.extend_from_slice(from.polygon(index));
        out.looks.push(from.looks[index]);
        out.land_uses.push(from.land_uses[index]);
    }
}

// The render chunk that draws a block's free parcels: the one holding its smallest outline
// vertex (`owned_blocks`).
fn owner_chunk(block: &RoadBlock) -> [i32; 2] {
    let p = block.input.outline[0];
    [
        (p[0] + block.origin[0]).div_euclid(CHUNK_MM) as i32,
        (p[1] + block.origin[1]).div_euclid(CHUNK_MM) as i32,
    ]
}

/// A block's bounding box in world millimetres, `[least x, least z, greatest x, greatest z]`.
pub(crate) fn block_box(block: &RoadBlock) -> [i64; 4] {
    let o = block.origin;
    (block.input.outline.iter()).fold([i64::MAX, i64::MAX, i64::MIN, i64::MIN], |b, p| {
        [
            b[0].min(p[0] + o[0]),
            b[1].min(p[1] + o[1]),
            b[2].max(p[0] + o[0]),
            b[3].max(p[1] + o[1]),
        ]
    })
}
