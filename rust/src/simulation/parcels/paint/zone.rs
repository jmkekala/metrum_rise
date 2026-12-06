// SPDX-License-Identifier: GPL-3.0-or-later

//! What paint zones (`docs/parcels.md` section 2, "a block with more than one land use"): the
//! count of a block's paint, the land use that sets its cut, each parcel's land use, and which
//! blocks must be counted again after a gesture or a road edit.
//!
//! All of it is a pure function of a block, its parcels and the raster, in integers.

use super::super::blocks::{RoadBlock, split_blocks};
use super::super::box_split::{BoxSplit, box_split_tree};
use super::super::check::frontage_flags;
use super::super::land_use::LandUse;
use super::super::rect::{RectScratch, rect_any, rect_fit};
use super::super::split_block;
use super::super::types::{Block, Parcel, ParcelKind, Point, SplitMethod};
use super::change::TexelChange;
use super::raster::{ChunkKey, PaintRaster, Texel, chunk_of};
use super::scan::{ScanScratch, holds, outline_spans};
use super::value::{PAINT_VALUES, Paint};

/// The painted texels of one block, by value: the texels whose centres its outline holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PaintCounts {
    /// Texels per paint code ([`Paint::code`]): none, the nine land uses, keep empty, park.
    pub texels: [u32; PAINT_VALUES],
}

impl PaintCounts {
    /// The texels painted `value`.
    pub fn of(&self, value: Paint) -> u32 {
        self.texels[usize::from(value.code())]
    }

    /// The land use that sets the block's cut: the one with the most texels, a tie to the lower
    /// id; `None` when no land use is painted. None, "keep empty" and "park" are not counted.
    /// Land uses are counted apart even when they share a profile.
    pub fn majority(&self) -> Option<LandUse> {
        let mut best: Option<(u32, LandUse)> = None;
        for u in LandUse::ALL {
            let n = self.of(Paint::Land(u));
            // ascending ids: only a greater count takes over, so a tie stays with the lower
            if n > 0 && best.is_none_or(|(m, _)| n > m) {
                best = Some((n, u));
            }
        }
        best.map(|b| b.1)
    }
}

/// What the paint's routines did, counted: the proof that their cost follows the edited land.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PaintCounters {
    /// Blocks whose paint was counted.
    pub blocks_counted: u64,
    /// Texels read by those counts.
    pub texels_counted: u64,
    /// Blocks of the chunks a gesture changed that were looked at to find those to count again.
    pub blocks_looked_at: u64,
    /// Changed texels tested against a block's outline to find those to count again.
    pub texels_tested: u64,
}

/// Counts the paint of `block`: every texel whose centre its outline holds (the row scan's
/// half-open rule). Land under a road is in no block, so paint there counts nowhere.
/// `O(rows x n + texels)`; no allocation once the scratch has grown.
pub fn count_block(
    raster: &PaintRaster,
    block: &RoadBlock,
    scratch: &mut ScanScratch,
    counters: &mut PaintCounters,
) -> PaintCounts {
    let mut counts = PaintCounts::default();
    let outline = &block.input.outline;
    outline_spans(
        raster,
        block.origin,
        outline,
        (0, i32::MAX),
        scratch,
        |j, i0, i1| {
            raster.scan_row(j, i0, i1, |_, value| {
                counts.texels[usize::from(value.code())] += 1;
            });
            counters.texels_counted += (i1 - i0 + 1) as u64;
        },
    );
    counters.blocks_counted += 1;
    counts
}

/// The texel at the centre of the building rectangle of `parcel` in `block` (origin `origin`)
/// cut with a profile of `W x D` = `rect`: the rectangle at the parcel's frontage by geometry,
/// anywhere in it for a dead-end parcel, as the kernel's checker finds it. `None` when no
/// rectangle fits or its centre is outside the world.
pub fn rect_centre_texel(
    raster: &PaintRaster,
    origin: Point,
    block: &Block,
    rect: (i64, i64),
    parcel: &Parcel,
    flags: &mut Vec<bool>,
    scratch: &mut RectScratch,
) -> Option<Texel> {
    let found = if parcel.kind == ParcelKind::DeadEnd {
        rect_any(&parcel.polygon, rect.0, rect.1, scratch)
    } else {
        frontage_flags(block, &parcel.polygon, flags);
        rect_fit(&parcel.polygon, flags, rect.0, rect.1, scratch)
    }?;
    let (num, den) = found.centre();
    raster.texel_at_fraction(num, den, origin)
}

/// One block the split was given for a painted block (`docs/parcels.md` section 3.10): the
/// block itself, or one of its roots, with the parcels it gave and, under the box split, its
/// tree, which joined plots read (section 10.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CutRoot {
    /// The block the split was given, in the split's normal form, with the built parcels it
    /// holds; in the painted block's frame.
    pub block: Block,
    /// Its first parcel in [`PaintedCut::parcels`]; its parcels run to the next root's first,
    /// or to the end of the free parcels.
    pub first: u32,
    /// The box split's tree of this block ([`box_split_tree`]), its parcels taken out into
    /// [`PaintedCut::parcels`] (a tree node's `parcel` counts from [`Self::first`]); `None`
    /// under the strips.
    pub tree: Option<BoxSplit>,
}

/// A painted block's cut: the land use that set it, its parcels, and each parcel's land use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaintedCut {
    /// The majority's land use; the cut is by its profile.
    pub land_use: LandUse,
    /// The free parcels of the split, root by root, then the block's built parcels as they were
    /// saved.
    pub parcels: Vec<Parcel>,
    /// How many of [`Self::parcels`] are free: the built ones follow them.
    pub free: u32,
    /// For each parcel, the land use painted at the centre of its building rectangle (of the
    /// cut's profile), or `None`: not zoned.
    pub zoned: Vec<Option<LandUse>>,
    /// For each parcel, the texel that holds the centre of its building rectangle
    /// ([`rect_centre_texel`]), or `None`: where its land use is read again after a gesture
    /// that leaves the block's majority ([`reread_zoned`]).
    pub centres: Vec<Option<Texel>>,
    /// The blocks the split was given ([`split_blocks`]): the block, or its roots in their
    /// order.
    pub roots: Vec<CutRoot>,
}

/// Cuts a painted block (`docs/parcels.md` section 2): by the profile of its majority's land
/// use, with its built parcels kept; each parcel takes the land use painted at its building
/// rectangle's centre. `None` when no land use is painted in it, or when the split's check
/// refuses the block. When the majority changes, the free parcels are cut by the other profile
/// and the built ones stay as saved.
///
/// The split is given what the reach rule gives it ([`split_blocks`], section 3.10): the whole
/// block under the strips and for large land, a deep closed block's roots under the box
/// split, whose parcels are in the block's frame. Its parcels are those of
/// [`split_road_block`](crate::simulation::parcels::blocks::split_road_block); under the box
/// split each root's tree is kept beside them ([`box_split_tree`], whose parcels are
/// [`box_split`](fn@crate::simulation::parcels::box_split)'s). A parcel's frontage is found by
/// geometry against the whole block's street edges, which hold every root's.
///
/// The split's cost (with the tree: one copy of each piece's outer ring), then
/// `O(k x (n s + rect))` for `k` parcels of `n` vertices against `s` street edges (the
/// frontage and the rectangle of each).
pub fn cut_painted(
    raster: &PaintRaster,
    block: &RoadBlock,
    counts: &PaintCounts,
) -> Option<PaintedCut> {
    let land_use = counts.majority()?;
    let profile = land_use.profile_in_force();
    let whole = Block::new(&block.input).ok()?;
    let mut parcels = Vec::new();
    let roots = (split_blocks(block, profile.method).into_iter())
        .map(|given| {
            let first = parcels.len() as u32;
            let tree = match profile.method {
                SplitMethod::Strips => {
                    parcels.extend(split_block(&given, &profile));
                    None
                }
                SplitMethod::BoxSplit => {
                    let mut split = box_split_tree(&given, &profile);
                    parcels.append(&mut split.parcels);
                    Some(split)
                }
            };
            CutRoot {
                block: given,
                first,
                tree,
            }
        })
        .collect();
    let free = parcels.len() as u32;
    parcels.extend(whole.built().iter().map(Parcel::built));
    let (mut flags, mut scratch) = (Vec::new(), RectScratch::default());
    let rect = (profile.rect_width, profile.rect_depth);
    let centres: Vec<Option<Texel>> = (parcels.iter())
        .map(|p| rect_centre_texel(raster, block.origin, &whole, rect, p, &mut flags, &mut scratch))
        .collect();
    let mut cut = PaintedCut {
        land_use,
        parcels,
        free,
        zoned: Vec::new(),
        centres,
        roots,
    };
    reread_zoned(raster, &mut cut);
    Some(cut)
}

/// Reads each parcel's land use of `cut` again at its building rectangle's centre: after a
/// gesture that left the block's majority, and so its cut, as it was (`docs/parcels.md`
/// section 19.3). `O(k log chunks)` for `k` parcels; no allocation once `zoned` has grown.
pub fn reread_zoned(raster: &PaintRaster, cut: &mut PaintedCut) {
    cut.zoned.clear();
    (cut.zoned).extend(
        (cut.centres.iter()).map(|t| t.and_then(|t| raster.get(t).land_use())),
    );
}

/// What the block store must offer the paint (`docs/parcels.md` section 3.13): the blocks of a
/// chunk, and a block's place.
pub trait PaintBlocks {
    /// Puts into `out` (cleared first) the keys of the blocks whose outlines' bounding boxes
    /// touch world cell `chunk`, ascending.
    fn blocks_in_chunk(&self, chunk: ChunkKey, out: &mut Vec<u64>);
    /// The block with key `key`.
    fn block(&self, key: u64) -> Option<&RoadBlock>;
}

// A block's bounding box in world millimetres, `[least x, least y, greatest x, greatest y]`.
fn world_bounds(block: &RoadBlock) -> [i64; 4] {
    let mut b = [i64::MAX, i64::MAX, i64::MIN, i64::MIN];
    for p in &block.input.outline {
        b[0] = b[0].min(p[0] + block.origin[0]);
        b[1] = b[1].min(p[1] + block.origin[1]);
        b[2] = b[2].max(p[0] + block.origin[0]);
        b[3] = b[3].max(p[1] + block.origin[1]);
    }
    b
}

/// The blocks whose count must be taken again, into `out` (ascending, without repeats): every
/// block among those of the chunks `changes` touch whose outline holds the centre of a changed
/// texel, and every block of `changed_blocks` (new, or with another outline; a gone block's key
/// is passed too and the caller drops its count).
///
/// `O(c log c + sum over the touched chunks of (blocks x (1 + texels in the box x n)))` for
/// `c` changes, testing a block's changed texels only inside its bounding box, one at a time
/// until one is held. Nothing is looked at when nothing changed.
pub fn blocks_to_count(
    raster: &PaintRaster,
    changes: &[TexelChange],
    changed_blocks: &[u64],
    index: &impl PaintBlocks,
    counters: &mut PaintCounters,
    out: &mut Vec<u64>,
) {
    out.clear();
    out.extend_from_slice(changed_blocks);
    let mut texels: Vec<Texel> = changes.iter().map(|c| c.texel).collect();
    texels.sort_unstable_by_key(|&t| (chunk_of(t), t));
    let mut keys = Vec::new();
    for run in texels.chunk_by(|a, b| chunk_of(*a) == chunk_of(*b)) {
        index.blocks_in_chunk(chunk_of(run[0]), &mut keys);
        for &key in &keys {
            let Some(block) = index.block(key) else {
                continue;
            };
            counters.blocks_looked_at += 1;
            let b = world_bounds(block);
            let held = run.iter().any(|&t| {
                let c = raster.centre(t);
                if c[0] < b[0] || c[0] > b[2] || c[1] < b[1] || c[1] > b[3] {
                    return false;
                }
                counters.texels_tested += 1;
                let local = [c[0] - block.origin[0], c[1] - block.origin[1]];
                holds(&block.input.outline, local)
            });
            if held {
                out.push(key);
            }
        }
    }
    out.sort_unstable();
    out.dedup();
}
