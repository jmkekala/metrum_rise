// SPDX-License-Identifier: GPL-3.0-or-later

//! The stroke along a road side (`docs/parcels.md` section 2): a band beside the curb, as deep
//! as the land use's building rectangle, along the stretch of curb under the drag.
//!
//! **The side.** The press picks the block whose outline holds it ([`block_at`]) and, in it,
//! the street edge nearest to the press (exact squared distances, the first edge of the
//! outline on a tie); its street side is the stroke's side. A press in no block, or in a block
//! with no street edge, paints nothing.
//!
//! **The stretch.** The press and the cursor are each put on the side's curb at their nearest
//! point (the first edge in run order on a tie). The stretch is the curb between those two
//! places, whichever way the drag went: dragging back shortens it.
//!
//! **The band.** A texel is in the band when its centre lies in the block, and within the depth
//! of the stretch: on the land side of a stretch edge, no farther from its line than the depth,
//! and between the perpendiculars at the edge's ends (at the stretch's two ends, the
//! perpendicular through the press or the cursor); or, at an inner vertex of the stretch,
//! within the depth of the vertex in the wedge past the one edge's end and before the next
//! edge's start, the gap a bend of the curb away from the land leaves between two edges' bands.
//! The depth is the building rectangle's depth `D` of the land use painted: a rectangle at the
//! curb is covered whole, and its centre, which zones the parcel, stays covered while the
//! rectangle stands back by up to `D / 2` less the texel's half diagonal. Erasing, "keep empty"
//! and "park" take the deepest rectangle of the nine land uses.

use super::super::blocks::RoadBlock;
use super::super::geom::{cmp_products, cross, dot, len2, sub};
use super::super::land_use::LandUse;
use super::super::types::{Block, EdgeKind, Point};
use super::change::TexelChange;
use super::fill::block_at;
use super::raster::{PaintRaster, TEXEL_MM};
use super::scan::{ScanScratch, outline_spans};
use super::value::Paint;
use std::cmp::Ordering;

/// How deep a stroke of `value` paints from the curb, in millimetres: the building rectangle's
/// depth of the land use's profile; for "none", "keep empty" and "park" the greatest of the
/// nine.
pub fn stroke_depth(value: Paint) -> i64 {
    match value.land_use() {
        Some(u) => u.profile_in_force().rect_depth,
        None => (LandUse::ALL.iter())
            .map(|u| u.profile_in_force().rect_depth)
            .max()
            .unwrap_or(0),
    }
}

// The squared distance from `q` to the segment from `a` to `b`, as a fraction.
fn dist2(a: Point, b: Point, q: Point) -> (i128, i128) {
    let d = sub(b, a);
    let (l2, t) = (len2(d), dot(sub(q, a), d));
    if t <= 0 {
        (len2(sub(q, a)), 1)
    } else if t >= l2 {
        (len2(sub(q, b)), 1)
    } else {
        let c = cross(d, sub(q, a));
        (c * c, l2)
    }
}

// The first of `edges` nearest to `q`, by index.
fn nearest(edges: impl Iterator<Item = (usize, [Point; 2])>, q: Point) -> Option<usize> {
    let mut best: Option<((i128, i128), usize)> = None;
    for (k, e) in edges {
        let d = dist2(e[0], e[1], q);
        if best.is_none_or(|(b, _)| cmp_products(d.0, b.1, b.0, d.1) == Ordering::Less) {
            best = Some((d, k));
        }
    }
    best.map(|b| b.1)
}

// A place on the side's curb: edge `k` of the run, at `t = dot(q - a, b - a)`, from 0 to
// `|b - a|^2`. Places order along the curb.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct CurbPos {
    k: usize,
    t: i128,
}

/// A stroke along one road side: the block and side its press picked.
#[derive(Clone, Debug)]
pub struct Stroke {
    key: u64,
    origin: Point,
    outline: Vec<Point>,
    // the side's edges in run order, in the block's frame
    curb: Vec<[Point; 2]>,
    press: CurbPos,
    value: Paint,
    depth: i64,
}

impl Stroke {
    /// The stroke pressed at the world point `press` among the blocks `blocks`, painting
    /// `value`; `None` when no block holds the press or its block has no street edge.
    /// `O(B + n)` for `B` vertices of the candidates and the block's `n`.
    pub fn begin(blocks: &[&RoadBlock], press: Point, value: Paint) -> Option<Stroke> {
        let road_block = block_at(blocks, press)?;
        let block = Block::new(&road_block.input).ok()?;
        let n = block.outline().len();
        let local = [
            press[0] - road_block.origin[0],
            press[1] - road_block.origin[1],
        ];
        let streets = (0..n)
            .filter(|&e| block.edge_kinds()[e] == EdgeKind::Street)
            .map(|e| {
                let (a, b) = block.edge(e);
                (e, [a, b])
            });
        let edge = nearest(streets, local)?;
        let side = block.sides()[block.edge_sides()[edge] as usize];
        let curb: Vec<[Point; 2]> = (0..side.edge_count as usize)
            .map(|m| {
                let (a, b) = block.edge((side.first_edge as usize + m) % n);
                [a, b]
            })
            .collect();
        let mut stroke = Stroke {
            key: block.key(),
            origin: road_block.origin,
            outline: block.outline().to_vec(),
            curb,
            press: CurbPos { k: 0, t: 0 },
            value,
            depth: stroke_depth(value),
        };
        stroke.press = stroke.place(local);
        Some(stroke)
    }

    /// The key of the block the stroke paints in.
    pub fn block_key(&self) -> u64 {
        self.key
    }

    /// How deep the band is, in millimetres ([`stroke_depth`]).
    pub fn depth(&self) -> i64 {
        self.depth
    }

    // The nearest place of the curb to `q` (block frame).
    fn place(&self, q: Point) -> CurbPos {
        let k = nearest(self.curb.iter().copied().enumerate(), q).unwrap_or(0);
        let [a, b] = self.curb[k];
        let d = sub(b, a);
        CurbPos {
            k,
            t: dot(sub(q, a), d).clamp(0, len2(d)),
        }
    }

    // Whether the point `c` (block frame) is in the band of the stretch `lo ..= hi`.
    fn in_band(&self, lo: CurbPos, hi: CurbPos, c: Point) -> bool {
        let depth2 = i128::from(self.depth) * i128::from(self.depth);
        for (k, &[a, b]) in self.curb.iter().enumerate().take(hi.k + 1).skip(lo.k) {
            let d = sub(b, a);
            let l2 = len2(d);
            let t = dot(sub(c, a), d);
            let t_lo = if k == lo.k { lo.t } else { 0 };
            let t_hi = if k == hi.k { hi.t } else { l2 };
            if t < t_lo || t > t_hi {
                continue;
            }
            let h = cross(d, sub(c, a));
            if h >= 0 && h * h <= depth2 * l2 {
                return true;
            }
        }
        // the wedge past edge k's end and before edge k + 1's start, at their shared vertex
        (lo.k..hi.k).any(|k| {
            let ([a, v], [_, b]) = (self.curb[k], self.curb[k + 1]);
            let w = sub(c, v);
            dot(w, sub(v, a)) > 0 && dot(w, sub(b, v)) < 0 && len2(w) <= depth2
        })
    }

    /// The changes of the stroke with the cursor at the world point `current`, into `out`
    /// (cleared first), in row order: every texel of the band whose value is not already the
    /// stroke's.
    ///
    /// `O(rows x n + T x s)` for the rows of the stretch's box grown by the depth, the block's
    /// `n` vertices, the `T` texels of the block in that box and the stretch's `s` edges; no
    /// allocation once the scratch and `out` have grown.
    pub fn changes(
        &self,
        raster: &PaintRaster,
        current: Point,
        scratch: &mut ScanScratch,
        out: &mut Vec<TexelChange>,
    ) {
        out.clear();
        let at = self.place([current[0] - self.origin[0], current[1] - self.origin[1]]);
        let (lo, hi) = (self.press.min(at), self.press.max(at));
        // the box of the stretch's edges grown by the depth, in world texels
        let mut bounds = [i64::MAX, i64::MAX, i64::MIN, i64::MIN];
        for e in &self.curb[lo.k..=hi.k] {
            for p in e {
                bounds[0] = bounds[0].min(p[0]);
                bounds[1] = bounds[1].min(p[1]);
                bounds[2] = bounds[2].max(p[0]);
                bounds[3] = bounds[3].max(p[1]);
            }
        }
        let world = raster.world().origin;
        // the texels whose centres lie in the box, on one axis
        let texels = |c: usize| {
            let first = bounds[c] - self.depth + self.origin[c] - world[c] - TEXEL_MM / 2;
            let last = bounds[c + 2] + self.depth + self.origin[c] - world[c] - TEXEL_MM / 2;
            (
                -(-first).div_euclid(TEXEL_MM) as i32,
                last.div_euclid(TEXEL_MM) as i32,
            )
        };
        let ((i0, i1), rows) = (texels(0), texels(1));
        outline_spans(
            raster,
            self.origin,
            &self.outline,
            rows,
            scratch,
            |j, a, b| {
                raster.scan_row(j, a.max(i0), b.min(i1), |texel, old| {
                    if old == self.value {
                        return;
                    }
                    let c = raster.centre(texel);
                    if self.in_band(lo, hi, [c[0] - self.origin[0], c[1] - self.origin[1]]) {
                        out.push(TexelChange {
                            texel,
                            old,
                            new: self.value,
                        });
                    }
                })
            },
        );
    }
}

/// The changes of a stroke of `value` pressed at `press` and dragged to `current` (world
/// points) among the blocks `blocks`: the pure function the session's preview and commit are.
pub fn stroke_changes(
    raster: &PaintRaster,
    blocks: &[&RoadBlock],
    press: Point,
    current: Point,
    value: Paint,
) -> Vec<TexelChange> {
    let mut out = Vec::new();
    if let Some(stroke) = Stroke::begin(blocks, press, value) {
        stroke.changes(raster, current, &mut ScanScratch::default(), &mut out);
    }
    out
}
