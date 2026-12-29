// SPDX-License-Identifier: GPL-3.0-or-later

//! The zoned free parcels filled exactly (`PARCEL-09` round V1, `docs/parcels.md` 20.19): each
//! zoned free parcel's polygon as triangles that cover it and nothing else, cut fine enough to lie
//! on the graded ground, in the parcel's land use. They replace the 2 m texel tint, whose stair
//! edges stood beside the exact outlines. Built parcels, free parcels on no land use and the curb
//! lines get no fill. Rendering data only, laid off the core with the outlines
//! ([`super::OutlinePlan::lay`]).
//!
//! **Triangles.** A polygon is cut into triangles by ear clipping (counter-clockwise, a vertex
//! repeated next to itself or lying on the line of its neighbours dropped); each triangle is then
//! cut into `n x n` equal triangles, `n` the least whole number that makes every edge at most
//! [`OUTLINE_STEP_M`] long: the outlines' step, so a fill's points are as far apart as an
//! outline's and the fill follows the ground between them as the line does.

use super::{ChunkParcels, FILL_PREVIEW, OUTLINE_STEP_M, OutlineLook};

// Below this (square metres, twice a triangle's area) three points count as on one line.
const FLAT_M2: f64 = 1e-6;

/// The fills of one chunk's zoned free parcels: vertices polygon by polygon, heights unset until
/// draped (`[x, y, z]`, `y` 0), each with its land use, and three indices a triangle. Buffers
/// reused.
#[derive(Default)]
pub(crate) struct FillTriangles {
    /// Every vertex, `[x, y, z]` metres.
    pub(crate) points: Vec<[f64; 3]>,
    /// Each filled polygon's first vertex (the pieces the drape lays in parallel).
    pub(crate) starts: Vec<u32>,
    /// Each vertex's land use id (1 to 7).
    pub(crate) land_uses: Vec<u8>,
    /// Three a triangle, counter-clockwise seen from above (`+y`), into [`Self::points`].
    pub(crate) indices: Vec<u32>,
    // scratch: a polygon's ring of vertex numbers, and its ears
    ring: Vec<usize>,
    ears: Vec<[usize; 3]>,
}

impl FillTriangles {
    /// The fills of `parcels`' zoned free parcels ([`OutlineLook::Free`], and
    /// [`OutlineLook::FreePreview`] with its land use flagged by [`FILL_PREVIEW`]).
    /// `O(sum v^3 + A / 32 m2)` for polygons of `v` vertices (an ear search is `O(v^2)`, parcels
    /// have tens of vertices) and the area `A` filled: about one vertex and two triangles per
    /// 32 m2.
    pub(crate) fn fill(&mut self, parcels: &ChunkParcels) {
        self.points.clear();
        self.starts.clear();
        self.land_uses.clear();
        self.indices.clear();
        for index in 0..parcels.starts.len() {
            let flag = match parcels.looks[index] {
                OutlineLook::Free => 0,
                OutlineLook::FreePreview => FILL_PREVIEW,
                _ => continue,
            };
            let polygon = parcels.polygon(index);
            ears(polygon, &mut self.ring, &mut self.ears);
            if self.ears.is_empty() {
                continue;
            }
            self.starts.push(self.points.len() as u32);
            let land_use = parcels.land_uses[index] + flag;
            for k in 0..self.ears.len() {
                let [a, b, c] = self.ears[k];
                self.subdivide(polygon[a], polygon[b], polygon[c], land_use);
            }
        }
    }

    // Triangle `a b c` (counter-clockwise, metres) cut into `n x n` triangles whose edges are at
    // most `OUTLINE_STEP_M`: the lattice `a + i (b - a) / n + j (c - a) / n`, `i + j <= n`, row
    // `j` holding `n - j + 1` points. `O(n^2)`.
    fn subdivide(&mut self, a: [f64; 2], b: [f64; 2], c: [f64; 2], land_use: u8) {
        let length = |p: [f64; 2], q: [f64; 2]| (q[0] - p[0]).hypot(q[1] - p[1]);
        let longest = length(a, b).max(length(b, c)).max(length(c, a));
        let n = ((longest / OUTLINE_STEP_M).ceil() as usize).max(1);
        let base = self.points.len() as u32;
        for j in 0..=n {
            for i in 0..=n - j {
                let (s, t) = (i as f64 / n as f64, j as f64 / n as f64);
                self.points.push([
                    a[0] + (b[0] - a[0]) * s + (c[0] - a[0]) * t,
                    0.0,
                    a[1] + (b[1] - a[1]) * s + (c[1] - a[1]) * t,
                ]);
                self.land_uses.push(land_use);
            }
        }
        let at = |i: usize, j: usize| base + (j * (n + 1) - j * j.saturating_sub(1) / 2 + i) as u32;
        for j in 0..n {
            for i in 0..n - j {
                self.indices.extend([at(i, j), at(i + 1, j), at(i, j + 1)]);
                if i + j + 1 < n {
                    self.indices.extend([at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)]);
                }
            }
        }
    }
}

// Twice the signed area of `a b c`: positive when counter-clockwise.
fn cross(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

// The ears of a simple polygon (metres, either way round) into `out`, counter-clockwise, as
// vertex numbers of `polygon`; `ring` is scratch. A vertex repeated next to itself, a closing
// repeat of the first and a vertex on the line of its neighbours are dropped; a polygon of no
// area gives none. Should no ear be found (a polygon the rounding made touch itself), the rest is
// fanned from its first vertex. `O(v^3)`.
pub(super) fn ears(polygon: &[[f64; 2]], ring: &mut Vec<usize>, out: &mut Vec<[usize; 3]>) {
    out.clear();
    ring.clear();
    for (k, p) in polygon.iter().enumerate() {
        if ring.last().is_none_or(|&last| polygon[last] != *p) {
            ring.push(k);
        }
    }
    while ring.len() > 1 && polygon[ring[0]] == polygon[ring[ring.len() - 1]] {
        ring.pop();
    }
    let area: f64 = (0..ring.len())
        .map(|k| {
            let (p, q) = (polygon[ring[k]], polygon[ring[(k + 1) % ring.len()]]);
            p[0] * q[1] - q[0] * p[1]
        })
        .sum();
    if ring.len() < 3 || area.abs() <= FLAT_M2 {
        return;
    }
    if area < 0.0 {
        ring.reverse();
    }
    while ring.len() > 3 {
        let len = ring.len();
        let mut clipped = false;
        for k in 0..len {
            let (prev, here, next) = (ring[(k + len - 1) % len], ring[k], ring[(k + 1) % len]);
            let turn = cross(polygon[prev], polygon[here], polygon[next]);
            if turn.abs() <= FLAT_M2 {
                // on the line of its neighbours: no area to fill there
                ring.remove(k);
                clipped = true;
                break;
            }
            if turn < 0.0 {
                continue;
            }
            // an ear holds no other vertex of the ring, on its edges included
            let (a, b, c) = (polygon[prev], polygon[here], polygon[next]);
            let holds = ring.iter().any(|&v| {
                if v == prev || v == here || v == next {
                    return false;
                }
                let p = polygon[v];
                p != a && p != b && p != c
                    && cross(a, b, p) >= -FLAT_M2
                    && cross(b, c, p) >= -FLAT_M2
                    && cross(c, a, p) >= -FLAT_M2
            });
            if !holds {
                out.push([prev, here, next]);
                ring.remove(k);
                clipped = true;
                break;
            }
        }
        if !clipped {
            for k in 1..ring.len() - 1 {
                out.push([ring[0], ring[k], ring[k + 1]]);
            }
            ring.clear();
            return;
        }
    }
    if cross(polygon[ring[0]], polygon[ring[1]], polygon[ring[2]]) > FLAT_M2 {
        out.push([ring[0], ring[1], ring[2]]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Twice the polygon's area (counter-clockwise positive).
    fn area2(polygon: &[[f64; 2]]) -> f64 {
        (0..polygon.len())
            .map(|k| {
                let (p, q) = (polygon[k], polygon[(k + 1) % polygon.len()]);
                p[0] * q[1] - q[0] * p[1]
            })
            .sum()
    }

    #[test]
    fn the_ears_cover_a_polygon_exactly_whatever_its_shape() {
        let shapes: [&[[f64; 2]]; 4] = [
            // a parcel with a vertex on its frontage between two others
            &[[0.0, 0.0], [12.0, 0.0], [25.0, 0.0], [25.0, 40.0], [0.0, 40.0]],
            // an L, one reflex corner
            &[[0.0, 0.0], [30.0, 0.0], [30.0, 10.0], [10.0, 10.0], [10.0, 40.0], [0.0, 40.0]],
            // clockwise, with a closing repeat and a doubled vertex
            &[[0.0, 0.0], [0.0, 30.0], [0.0, 30.0], [20.0, 30.0], [20.0, 0.0], [0.0, 0.0]],
            // a comb: three reflex corners
            &[
                [0.0, 0.0], [40.0, 0.0], [40.0, 30.0], [30.0, 30.0], [30.0, 10.0], [20.0, 10.0],
                [20.0, 30.0], [10.0, 30.0], [10.0, 10.0], [5.0, 10.0], [5.0, 30.0], [0.0, 30.0],
            ],
        ];
        let (mut ring, mut out) = (Vec::new(), Vec::new());
        for shape in shapes {
            ears(shape, &mut ring, &mut out);
            let total: f64 = out.iter().map(|&[a, b, c]| cross(shape[a], shape[b], shape[c])).sum();
            assert!((total - area2(shape).abs()).abs() < 1e-6, "{shape:?}: {total}");
            assert!(out.iter().all(|&[a, b, c]| cross(shape[a], shape[b], shape[c]) > 0.0));
        }
    }

    #[test]
    fn a_parcel_is_filled_by_triangles_no_longer_than_the_outline_step() {
        let mut parcels = ChunkParcels::default();
        let square = [[100_000, 0], [125_000, 0], [125_000, 40_000], [100_000, 40_000]];
        parcels.push(square.into_iter(), OutlineLook::Free, 4);
        parcels.push(square.into_iter(), OutlineLook::Built, 4);
        parcels.push(square.into_iter(), OutlineLook::FreeUnzoned, 0);
        let mut fills = FillTriangles::default();
        fills.fill(&parcels);
        // only the zoned free parcel, wholly, in its land use
        assert_eq!(fills.starts, [0]);
        assert!(fills.land_uses.iter().all(|&u| u == 4));
        let p = |i: u32| [fills.points[i as usize][0], fills.points[i as usize][2]];
        let mut area = 0.0;
        for t in fills.indices.chunks(3) {
            let (a, b, c) = (p(t[0]), p(t[1]), p(t[2]));
            let twice = cross(a, b, c);
            assert!(twice > 0.0, "counter-clockwise");
            area += twice / 2.0;
            for (u, v) in [(a, b), (b, c), (c, a)] {
                assert!((v[0] - u[0]).hypot(v[1] - u[1]) <= OUTLINE_STEP_M + 1e-9);
            }
            let inside = |q: &[f64; 2]| {
                (100.0 - 1e-9..=125.0 + 1e-9).contains(&q[0]) && (-1e-9..=40.0 + 1e-9).contains(&q[1])
            };
            assert!([a, b, c].iter().all(inside));
        }
        assert!((area - 1000.0).abs() < 1e-6, "{area}");
    }
}
