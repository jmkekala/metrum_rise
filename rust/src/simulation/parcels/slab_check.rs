// SPDX-License-Identifier: GPL-3.0-or-later

//! The separate check: areas by slabs, in floating point (`docs/parcels.md` section 13, item 1).
//!
//! It answers "do two polygons share area" and "does a polygon reach outside the land" by
//! measuring the areas, a way that has nothing in common with the exact tests. **It shares no
//! code with [`geom`](super::geom) or [`check`](super::check) and must never call them**: a
//! fault in an exact test is then a disagreement between the two, not a blind spot of both.
//!
//! The method. Cut the plane by a horizontal line at every vertex height and at every height
//! where two edges cross. Between two neighbouring lines (a slab) no edge starts, ends or
//! crosses another, so the edges that pass through the slab keep one left-to-right order, and
//! the land between two neighbouring edges is a trapezoid that lies wholly inside or wholly
//! outside each polygon. Summing trapezoids by which polygons cover them gives the area both
//! cover and the area only one covers.
//!
//! Coordinates are whole millimetres within a 2 km block, exact in 64-bit floating point; the
//! sums carry rounding of far under a square millimetre, and the answers are read against
//! [`TOLERANCE_MM2`]. Only addition, subtraction, multiplication, division and comparison are
//! used. Test support: built for tests only.

use super::types::Point;

/// Area in square millimetres below which the separate check calls two areas equal.
pub const TOLERANCE_MM2: f64 = 1.0;

/// The areas of the three parts two polygons divide their union into, in square millimetres.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PairAreas {
    /// Covered by both polygons.
    pub shared: f64,
    /// Covered by the first polygon only.
    pub only_a: f64,
    /// Covered by the second polygon only.
    pub only_b: f64,
}

// One edge that is not horizontal, written upward.
struct Edge {
    // lower end
    x_lo: f64,
    y_lo: f64,
    // upper end
    x_hi: f64,
    y_hi: f64,
    // +1 when the polygon runs upward along it, -1 downward
    turn: i32,
    // 0 for the first polygon, 1 for the second
    owner: usize,
}

impl Edge {
    fn x_at(&self, y: f64) -> f64 {
        self.x_lo + (self.x_hi - self.x_lo) * ((y - self.y_lo) / (self.y_hi - self.y_lo))
    }
}

// An edge inside one slab: its x at the slab's bottom and top.
struct Span {
    x_bottom: f64,
    x_top: f64,
    turn: i32,
    owner: usize,
}

/// The areas two polygons share and do not share, by slabs.
///
/// A point is covered by a polygon when the polygon winds round it a number of times that is
/// not zero, so either direction of a polygon gives the same areas, and a polygon that crosses
/// itself is measured as the land it covers. `O((v + x) e log e)` for `v` vertices, `e` edges
/// and `x` crossing heights (`x <= e^2`): a check for tests, not for the game.
pub fn pair_areas(a: &[Point], b: &[Point]) -> PairAreas {
    let mut edges: Vec<Edge> = Vec::new();
    let mut heights: Vec<f64> = Vec::new();
    for (owner, polygon) in [a, b].into_iter().enumerate() {
        let n = polygon.len();
        for i in 0..n {
            let (p, q) = (polygon[i], polygon[(i + 1) % n]);
            let (px, py, qx, qy) = (p[0] as f64, p[1] as f64, q[0] as f64, q[1] as f64);
            heights.push(py);
            if py < qy {
                edges.push(Edge {
                    x_lo: px,
                    y_lo: py,
                    x_hi: qx,
                    y_hi: qy,
                    turn: 1,
                    owner,
                });
            } else if py > qy {
                edges.push(Edge {
                    x_lo: qx,
                    y_lo: qy,
                    x_hi: px,
                    y_hi: py,
                    turn: -1,
                    owner,
                });
            }
        }
    }
    // Heights where two edges' lines meet inside the heights both edges span. A height too
    // many only adds a slab; none may be missed.
    for i in 0..edges.len() {
        for j in i + 1..edges.len() {
            let (e, f) = (&edges[i], &edges[j]);
            let (ex, ey) = (e.x_hi - e.x_lo, e.y_hi - e.y_lo);
            let (fx, fy) = (f.x_hi - f.x_lo, f.y_hi - f.y_lo);
            let det = ex * fy - ey * fx;
            if det == 0.0 {
                continue;
            }
            let t = ((f.x_lo - e.x_lo) * fy - (f.y_lo - e.y_lo) * fx) / det;
            let y = e.y_lo + t * ey;
            if y > e.y_lo.max(f.y_lo) && y < e.y_hi.min(f.y_hi) {
                heights.push(y);
            }
        }
    }
    heights.sort_by(f64::total_cmp);
    heights.dedup();

    // areas by cover: index 1 the first polygon only, 2 the second only, 3 both
    let mut area = [0.0f64; 4];
    let mut spans: Vec<Span> = Vec::new();
    for pair in heights.windows(2) {
        let (y0, y1) = (pair[0], pair[1]);
        spans.clear();
        for e in &edges {
            if e.y_lo <= y0 && e.y_hi >= y1 {
                spans.push(Span {
                    x_bottom: e.x_at(y0),
                    x_top: e.x_at(y1),
                    turn: e.turn,
                    owner: e.owner,
                });
            }
        }
        // left to right at the slab's middle height; edges that lie on each other are in any
        // order, with nothing between them
        spans.sort_by(|s, t| (s.x_bottom + s.x_top).total_cmp(&(t.x_bottom + t.x_top)));
        let mut winding = [0i32; 2];
        for k in 0..spans.len().saturating_sub(1) {
            let (s, t) = (&spans[k], &spans[k + 1]);
            winding[s.owner] += s.turn;
            let cover = (winding[0] != 0) as usize + 2 * (winding[1] != 0) as usize;
            let widths = (t.x_bottom - s.x_bottom) + (t.x_top - s.x_top);
            area[cover] += 0.5 * widths * (y1 - y0);
        }
    }
    PairAreas {
        shared: area[3],
        only_a: area[1],
        only_b: area[2],
    }
}

/// The area two polygons share, in square millimetres.
pub fn shared_area(a: &[Point], b: &[Point]) -> f64 {
    pair_areas(a, b).shared
}

/// The area of `polygon` that lies outside `land`, in square millimetres.
pub fn area_outside(land: &[Point], polygon: &[Point]) -> f64 {
    pair_areas(land, polygon).only_b
}

/// The area of the land a polygon covers, in square millimetres.
pub fn covered_area(polygon: &[Point]) -> f64 {
    pair_areas(polygon, &[]).only_a
}

/// The polygon's signed area by the shoelace sum, in square millimetres: positive when it runs
/// counter-clockwise.
pub fn signed_area(polygon: &[Point]) -> f64 {
    let n = polygon.len();
    let mut sum = 0.0;
    for i in 0..n {
        let (p, q) = (polygon[i], polygon[(i + 1) % n]);
        sum += p[0] as f64 * q[1] as f64 - p[1] as f64 * q[0] as f64;
    }
    0.5 * sum
}

/// How much more land a polygon covers than its signed area says, in square millimetres.
/// Zero for a simple counter-clockwise polygon; positive when the polygon crosses itself or
/// runs clockwise. It does not see a polygon that only touches itself.
pub fn area_defect(polygon: &[Point]) -> f64 {
    covered_area(polygon) - signed_area(polygon)
}

/// What the separate check found in one block's result.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SlabReport {
    /// Pairs of polygons that share more than the tolerance.
    pub overlapping_pairs: u32,
    /// The largest area one pair shares, in square millimetres.
    pub largest_overlap: f64,
    /// Polygons with more than the tolerance outside the land.
    pub outside: u32,
    /// The largest area one polygon has outside the land, in square millimetres.
    pub largest_outside: f64,
    /// Polygons that cross themselves or run clockwise ([`area_defect`] over the tolerance).
    pub invalid: u32,
    /// The first pair that shares area, as indices into the checked list.
    pub first_overlap: Option<(u32, u32)>,
}

impl SlabReport {
    /// Whether the separate check found nothing.
    pub fn is_clean(&self) -> bool {
        self.overlapping_pairs == 0 && self.outside == 0 && self.invalid == 0
    }
}

// [least x, least y, greatest x, greatest y] of a polygon.
fn extent(polygon: &[Point]) -> [i64; 4] {
    let mut r = [i64::MAX, i64::MAX, i64::MIN, i64::MIN];
    for p in polygon {
        r[0] = r[0].min(p[0]);
        r[1] = r[1].min(p[1]);
        r[2] = r[2].max(p[0]);
        r[3] = r[3].max(p[1]);
    }
    r
}

/// Checks one block's result by areas: no two polygons share more than the tolerance, none has
/// more than the tolerance outside the land, none crosses itself.
///
/// `polygons` are the result's parcels, built ones included if wanted. Every pair whose boxes
/// share area is measured.
pub fn check_block<'a>(
    land: &[Point],
    polygons: impl IntoIterator<Item = &'a [Point]>,
) -> SlabReport {
    let polygons: Vec<&[Point]> = polygons.into_iter().collect();
    let boxes: Vec<[i64; 4]> = polygons.iter().map(|p| extent(p)).collect();
    let mut report = SlabReport::default();
    for (i, p) in polygons.iter().enumerate() {
        if area_defect(p) > TOLERANCE_MM2 {
            report.invalid += 1;
        }
        let out = area_outside(land, p);
        report.largest_outside = report.largest_outside.max(out);
        if out > TOLERANCE_MM2 {
            report.outside += 1;
        }
        for j in i + 1..polygons.len() {
            let (r, s) = (boxes[i], boxes[j]);
            if r[2] <= s[0] || s[2] <= r[0] || r[3] <= s[1] || s[3] <= r[1] {
                continue;
            }
            let shared = shared_area(p, polygons[j]);
            report.largest_overlap = report.largest_overlap.max(shared);
            if shared > TOLERANCE_MM2 {
                report.overlapping_pairs += 1;
                report.first_overlap.get_or_insert((i as u32, j as u32));
            }
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn two_squares_that_share_a_quarter() {
        let a = [[0, 0], [10, 0], [10, 10], [0, 10]];
        let b = [[5, 5], [15, 5], [15, 15], [5, 15]];
        let r = pair_areas(&a, &b);
        assert!(close(r.shared, 25.0) && close(r.only_a, 75.0) && close(r.only_b, 75.0));
        // either direction of a polygon gives the same areas
        let mut cw = b;
        cw.reverse();
        assert_eq!(pair_areas(&a, &cw), r);
    }

    #[test]
    fn squares_that_share_only_an_edge_share_no_area() {
        let a = [[0, 0], [10, 0], [10, 10], [0, 10]];
        let b = [[10, 0], [20, 0], [20, 10], [10, 10]];
        assert_eq!(shared_area(&a, &b), 0.0);
        assert!(close(area_outside(&a, &b), 100.0));
    }

    #[test]
    fn crossing_edges_are_cut_at_the_crossing_height() {
        // two triangles whose slanted edges cross at (5, 5); they share the kite
        // (5,5) (10,0)... measured against the plain formula for two right triangles
        let a = [[0, 0], [10, 0], [10, 10]];
        let b = [[0, 10], [0, 0], [10, 0]];
        // shared: the triangle (0,0) (10,0) (5,5), area 25
        assert!(close(shared_area(&a, &b), 25.0));
    }

    #[test]
    fn a_bow_tie_has_an_area_defect_and_a_square_has_none() {
        let square = [[0, 0], [10, 0], [10, 10], [0, 10]];
        assert!(close(area_defect(&square), 0.0));
        assert!(close(covered_area(&square), 100.0));
        let bow_tie = [[0, 0], [10, 10], [10, 0], [0, 10]];
        // two triangles of 25 each, wound opposite ways: signed area 0, covered 50
        assert!(close(signed_area(&bow_tie), 0.0));
        assert!(close(covered_area(&bow_tie), 50.0));
        let mut clockwise = square;
        clockwise.reverse();
        assert!(close(area_defect(&clockwise), 200.0));
    }

    #[test]
    fn check_block_counts_each_kind_of_area_fault() {
        let land: [Point; 4] = [[0, 0], [100, 0], [100, 100], [0, 100]];
        let good: [Point; 4] = [[0, 0], [40, 0], [40, 40], [0, 40]];
        let beside: [Point; 4] = [[40, 0], [80, 0], [80, 40], [40, 40]];
        let over: [Point; 4] = [[30, 10], [50, 10], [50, 30], [30, 30]];
        let out: [Point; 4] = [[90, 90], [110, 90], [110, 110], [90, 110]];
        let clean = check_block(&land, [&good[..], &beside[..]]);
        assert!(clean.is_clean());
        assert_eq!(clean.largest_overlap, 0.0);
        let bad = check_block(&land, [&good[..], &beside[..], &over[..], &out[..]]);
        assert_eq!((bad.overlapping_pairs, bad.outside, bad.invalid), (2, 1, 0));
        assert_eq!(bad.first_overlap, Some((0, 2)));
        assert!(close(bad.largest_overlap, 200.0));
        assert!(close(bad.largest_outside, 300.0));
    }
}
