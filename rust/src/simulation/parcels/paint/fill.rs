// SPDX-License-Identifier: GPL-3.0-or-later

//! Block fill (`docs/parcels.md` section 2): one click paints the whole block under it.
//!
//! The block under the click is the one whose outline holds the click by the row scan's
//! half-open rule ([`holds`]); blocks do not overlap, so at most one does. The fill writes every
//! texel whose centre the outline holds, except those painted "keep empty" or "park". A click
//! in no block paints nothing: land under a road, or land no street reaches, is in no block.

use super::super::blocks::RoadBlock;
use super::super::types::Point;
use super::change::TexelChange;
use super::raster::PaintRaster;
use super::scan::{ScanScratch, holds, outline_spans};
use super::value::Paint;

/// The block among `blocks` whose outline holds the world point `p` (half-open rule), if any.
/// `O(sum of their vertices)`.
pub fn block_at<'a>(blocks: &[&'a RoadBlock], p: Point) -> Option<&'a RoadBlock> {
    blocks
        .iter()
        .copied()
        .find(|b| holds(&b.input.outline, [p[0] - b.origin[0], p[1] - b.origin[1]]))
}

/// The changes of a block fill of `value` clicked at the world point `click`, among the blocks
/// `blocks` (those near the click; the block store's entries of the click's chunk), into `out`
/// (cleared first), in row order. Nothing when no block holds the click.
///
/// `O(B + rows x n + texels)` for `B` vertices of the candidates and a block of `n` vertices;
/// no allocation once the scratch and `out` have grown.
pub fn fill_changes(
    raster: &PaintRaster,
    blocks: &[&RoadBlock],
    click: Point,
    value: Paint,
    scratch: &mut ScanScratch,
    out: &mut Vec<TexelChange>,
) {
    out.clear();
    let Some(block) = block_at(blocks, click) else {
        return;
    };
    let outline = &block.input.outline;
    outline_spans(
        raster,
        block.origin,
        outline,
        (0, i32::MAX),
        scratch,
        |j, i0, i1| {
            raster.scan_row(j, i0, i1, |texel, old| {
                if !old.kept_by_fill() && old != value {
                    out.push(TexelChange {
                        texel,
                        old,
                        new: value,
                    });
                }
            })
        },
    );
}
