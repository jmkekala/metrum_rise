// SPDX-License-Identifier: GPL-3.0-or-later

//! The row scan of a block's outline over the paint lattice (`docs/parcels.md` section 3.13):
//! for each row of texels, the spans whose centres lie inside the outline.
//!
//! A texel centre is a whole millimetre, so the test is exact. It is the half-open rule of
//! section 11 along the row: an edge crosses the row at height `y` when one end is at or below
//! `y` and the other above it, and a centre at `x` is inside when an odd number of crossings
//! lie at or left of `x`. A centre on a left or lower edge of the outline is inside, one on a
//! right or upper edge is not, so two outlines that share an edge never both hold a centre.

use super::super::types::Point;
use super::raster::{PaintRaster, TEXEL_MM};

/// Buffers of the row scan, kept by the caller so that a run of scans allocates once.
#[derive(Clone, Debug, Default)]
pub struct ScanScratch {
    // the crossings of one row: x as the fraction (numerator, positive denominator)
    crossings: Vec<(i128, i128)>,
}

// `ceil(a / b)` for a positive `b`.
fn ceil_div(a: i128, b: i128) -> i128 {
    -(-a).div_euclid(b)
}

// The crossing of edge `a -> b` with the row at height `y` as a fraction of positive
// denominator, when the edge crosses it by the half-open rule.
fn crossing(a: Point, b: Point, y: i128) -> Option<(i128, i128)> {
    let (ay, by) = (i128::from(a[1]), i128::from(b[1]));
    if !((ay <= y && y < by) || (by <= y && y < ay)) {
        return None;
    }
    let (ax, bx) = (i128::from(a[0]), i128::from(b[0]));
    let (num, den) = (ax * (by - ay) + (y - ay) * (bx - ax), by - ay);
    Some(if den < 0 { (-num, -den) } else { (num, den) })
}

/// Whether the outline holds the point `q`, both in one frame, by the half-open rule of the
/// row scan: exactly the points a texel centre would be counted at. `O(n)`.
pub fn holds(outline: &[Point], q: Point) -> bool {
    let n = outline.len();
    let mut odd = false;
    for k in 0..n {
        if let Some((num, den)) = crossing(outline[k], outline[(k + 1) % n], i128::from(q[1]))
            && num <= i128::from(q[0]) * den
        {
            odd = !odd;
        }
    }
    odd
}

/// Calls `span(j, i0, i1)` for every row `j` of `raster`'s texels and every run `i0 ..= i1` of
/// it whose centres lie inside `outline`, rows ascending and runs left to right. `outline` is
/// counted from the world lattice point `origin` (a block's origin), and is a simple polygon.
/// Only rows `rows.0 ..= rows.1` are scanned, and only texels in the world are given.
///
/// `O(rows x n + crossings log crossings)` for `n` outline vertices; no allocation once the
/// scratch has grown.
pub fn outline_spans(
    raster: &PaintRaster,
    origin: Point,
    outline: &[Point],
    rows: (i32, i32),
    scratch: &mut ScanScratch,
    mut span: impl FnMut(i32, i32, i32),
) {
    let n = outline.len();
    if n < 3 {
        return;
    }
    let world = raster.world().origin;
    let tm = i128::from(TEXEL_MM);
    // the centre of texel (0, 0) in the outline's frame
    let base = [
        i128::from(world[0] - origin[0]) + tm / 2,
        i128::from(world[1] - origin[1]) + tm / 2,
    ];
    let (lo, hi) = outline.iter().fold((i64::MAX, i64::MIN), |(lo, hi), p| {
        (lo.min(p[1]), hi.max(p[1]))
    });
    let size = raster.size();
    let first = ceil_div(i128::from(lo) - base[1], tm).max(i128::from(rows.0.max(0)));
    let last = (i128::from(hi) - base[1])
        .div_euclid(tm)
        .min(i128::from(rows.1.min(size[1] - 1)));
    let mut j = first;
    while j <= last {
        let y = base[1] + tm * j;
        let crossings = &mut scratch.crossings;
        crossings.clear();
        for k in 0..n {
            if let Some(c) = crossing(outline[k], outline[(k + 1) % n], y) {
                crossings.push(c);
            }
        }
        crossings.sort_unstable_by(|a, b| (a.0 * b.1).cmp(&(b.0 * a.1)));
        for &[(n1, d1), (n2, d2)] in crossings.as_chunks::<2>().0 {
            // the first centre at or right of the entry, the last centre left of the exit
            let i0 = ceil_div(n1 - base[0] * d1, tm * d1).max(0);
            let i1 = (ceil_div(n2 - base[0] * d2, tm * d2) - 1).min(i128::from(size[0] - 1));
            if i0 <= i1 {
                span(j as i32, i0 as i32, i1 as i32);
            }
        }
        j += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::blocks::WorldFrame;
    use super::*;

    fn raster() -> PaintRaster {
        PaintRaster::new(WorldFrame::new((0.0, 0.0), (1024.0, 1024.0)))
    }

    // Every texel centre of a box of texels, tested one by one with `holds`.
    fn by_points(r: &PaintRaster, origin: Point, outline: &[Point]) -> Vec<(i32, i32)> {
        let mut out = Vec::new();
        r.scan([0, 0], [80, 80], |t, _| {
            let c = r.centre(t);
            if holds(outline, [c[0] - origin[0], c[1] - origin[1]]) {
                out.push((t[1], t[0]));
            }
        });
        out
    }

    fn by_spans(r: &PaintRaster, origin: Point, outline: &[Point]) -> Vec<(i32, i32)> {
        let mut out = Vec::new();
        let mut scratch = ScanScratch::default();
        outline_spans(
            r,
            origin,
            outline,
            (0, i32::MAX),
            &mut scratch,
            |j, i0, i1| out.extend((i0..=i1).map(|i| (j, i))),
        );
        out
    }

    #[test]
    fn spans_are_the_centres_the_point_test_holds() {
        let r = raster();
        // a square on texel centres: its left and lower edges hold their centres, the right
        // and upper do not
        let square = [
            [1_000, 1_000],
            [9_000, 1_000],
            [9_000, 9_000],
            [1_000, 9_000],
        ];
        let got = by_spans(&r, [0, 0], &square);
        assert_eq!(got.len(), 16);
        assert_eq!(got.first(), Some(&(0, 0)));
        assert_eq!(got.last(), Some(&(3, 3)));
        assert_eq!(by_points(&r, [0, 0], &square), got);
        // a notched outline counted from another origin, with slanted edges and a vertex on a
        // row of centres
        let origin = [4_000, 6_000];
        let notched = [
            [0, 0],
            [60_123, 1_000],
            [61_000, 40_000],
            [30_000, 40_000],
            [30_000, 15_000],
            [20_000, 15_000],
            [21_000, 41_001],
            [-3_000, 40_000],
        ];
        let got = by_spans(&r, origin, &notched);
        assert_eq!(by_points(&r, origin, &notched), got);
        assert!(!got.contains(&(13, 14)), "the notch holds no centre");
        assert!(got.contains(&(13, 10)) && got.contains(&(13, 20)));
    }

    #[test]
    fn two_outlines_that_share_an_edge_never_both_hold_a_centre() {
        let r = raster();
        // the shared edge runs through a column of centres, then slants
        let west = [
            [0, 0],
            [11_000, 0],
            [11_000, 10_000],
            [13_000, 20_000],
            [0, 20_000],
        ];
        let east = [
            [11_000, 0],
            [30_000, 0],
            [30_000, 20_000],
            [13_000, 20_000],
            [11_000, 10_000],
        ];
        let both = [[0, 0], [30_000, 0], [30_000, 20_000], [0, 20_000]];
        let (w, e, all) = (
            by_spans(&r, [0, 0], &west),
            by_spans(&r, [0, 0], &east),
            by_spans(&r, [0, 0], &both),
        );
        assert!(w.iter().all(|t| !e.contains(t)));
        assert_eq!(w.len() + e.len(), all.len());
        // the centre (11, 1) on the shared edge goes to the outline that has it as a left edge
        assert!(e.contains(&(0, 5)) && !w.contains(&(0, 5)));
    }
}
