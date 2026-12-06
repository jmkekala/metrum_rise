// SPDX-License-Identifier: GPL-3.0-or-later

//! What paint zones (`docs/parcels.md` section 2, "a block with more than one land use"): the
//! count of a block's paint, the land use that sets its cut, each parcel's land use, and which
//! blocks must be counted again after a gesture or a road edit.
//!
//! All of it is a pure function of a block, its parcels and the raster, in integers.

use super::super::blocks::RoadBlock;
use super::super::check::frontage_flags;
use super::super::land_use::LandUse;
use super::super::rect::{RectScratch, rect_any, rect_fit};
use super::super::split_block;
use super::super::types::{Block, Parcel, ParcelKind, Point};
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

/// A painted block's cut: the land use that set it, its parcels, and each parcel's land use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaintedCut {
    /// The majority's land use; the cut is by its profile.
    pub land_use: LandUse,
    /// The free parcels of the split, then the block's built parcels as they were saved.
    pub parcels: Vec<Parcel>,
    /// For each parcel, the land use painted at the centre of its building rectangle (of the
    /// cut's profile), or `None`: not zoned.
    pub zoned: Vec<Option<LandUse>>,
}

/// Cuts a painted block (`docs/parcels.md` section 2): by the profile of its majority's land
/// use, with its built parcels kept; each parcel takes the land use painted at its building
/// rectangle's centre. `None` when no land use is painted in it. When the majority changes,
/// the free parcels are cut by the other profile and the built ones stay as saved.
///
/// The split's cost, then `O(k x (n s + rect))` for `k` parcels of `n` vertices against `s`
/// street edges (the frontage and the rectangle of each).
pub fn cut_painted(
    raster: &PaintRaster,
    origin: Point,
    block: &Block,
    counts: &PaintCounts,
) -> Option<PaintedCut> {
    let land_use = counts.majority()?;
    let profile = land_use.profile_in_force();
    let mut parcels = split_block(block, &profile);
    parcels.extend(block.built().iter().map(Parcel::built));
    let (mut flags, mut scratch) = (Vec::new(), RectScratch::default());
    let rect = (profile.rect_width, profile.rect_depth);
    let zoned = parcels
        .iter()
        .map(|p| {
            let t = rect_centre_texel(raster, origin, block, rect, p, &mut flags, &mut scratch)?;
            raster.get(t).land_use()
        })
        .collect();
    Some(PaintedCut {
        land_use,
        parcels,
        zoned,
    })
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
