// SPDX-License-Identifier: GPL-3.0-or-later

//! Seams (`TERRAIN-07`): the segments the graded terrain ties in to, their canonical keys, and
//! one seam's nearest point, distance, height and side at a world point.

use crate::simulation::network::roadbed::{PieceId, RoadVec3, RoadbedSystem, WallSegment};
use wide::{CmpGe, CmpLe, f64x4};

/// What a seam bounds. Every kind ties in at the slope ratio
/// [`super::grade::TIE_IN_SLOPE`].
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum SeamKind {
    /// One grounded outer-chain segment of the roadbed, road on its left.
    Road,
    /// One side of a building site's support footprint at its support height, oriented
    /// counter-clockwise (positive signed area in XZ), the pad on its left (`TERRAIN-07-C`).
    Pad,
    /// One segment of a wall run across a structure mouth (`TERRAIN-07-C`, `docs/terrain.md`
    /// T22 4 (a)), the grounded road on its left: no cone, never a sample's nearest seam; the
    /// bake builds wall faces along it from its height to the graded ground.
    Wall,
}

/// One seam segment in world metres `[x, height, z]`, its height linear along it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seam {
    /// Start point.
    pub a: [f64; 3],
    /// End point.
    pub b: [f64; 3],
    /// What the seam bounds.
    pub kind: SeamKind,
    /// A road seam of a tunnel's approach (`ROAD-61` round R8e,
    /// [`crate::simulation::network::roadbed::PieceMesh::retained`]): the graded ground beside it
    /// is retained, its cone bounds a value from below only (`h - k d`), and a covered sample
    /// naming it takes the ground's value, so the cut edge along it is the ground and the bake
    /// walls the road from its height up to it. `false` for every other seam.
    pub retained: bool,
}

impl Seam {
    /// Canonical key: the bits of `a` then `b`. Never a piece, edge or building id, so a split
    /// that renumbers pieces leaves the keys of unchanged geometry equal. The tile inputs list
    /// the retained road seams' keys apart ([`super::TileInputs::seams`]).
    pub fn key(&self) -> [u64; 6] {
        // Written out: `map` is a call for each comparison of a sort in the test builds, which
        // sort seams for a fifth of a town's build (`CODE-45`).
        let ([ax, ay, az], [bx, by, bz]) = (self.a, self.b);
        [ax.to_bits(), ay.to_bits(), az.to_bits(), bx.to_bits(), by.to_bits(), bz.to_bits()]
    }

    /// The window order of road seams: by [`Self::key`], a retained seam after an ordinary one
    /// with the same key, so a window is a function of the geometry and the flags alone.
    pub(super) fn order(&self) -> ([u64; 6], bool) {
        (self.key(), self.retained)
    }

    /// XZ bounds `[min_x, min_z, max_x, max_z]`.
    pub fn box_xz(&self) -> [f64; 4] {
        [
            self.a[0].min(self.b[0]),
            self.a[2].min(self.b[2]),
            self.a[0].max(self.b[0]),
            self.a[2].max(self.b[2]),
        ]
    }

    /// Lowest and highest height along the seam.
    pub(super) fn height_range(&self) -> (f64, f64) {
        (self.a[1].min(self.b[1]), self.a[1].max(self.b[1]))
    }

    /// The seam at the world XZ point `(x, z)`, in `f64` with exact clamps: the nearest point is
    /// `a` or `b` itself where the projection parameter leaves `[0, 1]`.
    pub(super) fn at(&self, x: f64, z: f64) -> SeamAt {
        segment_at(self.a, self.b, x, z)
    }

    /// [`Self::at`]'s distance and height at `N` points `(xs[l], z)` of one lattice row, the
    /// same operations per lane in the same order, so each lane equals `at` bitwise. The clamps
    /// are selects rather than branches, so the lanes compile to vector instructions. `O(N)`.
    pub(super) fn at_lanes<const N: usize>(&self, xs: &[f64; N], z: f64) -> ([f64; N], [f64; N]) {
        let [ax, ay, az] = self.a;
        let [bx, by, bz] = self.b;
        let (dx, dz) = (bx - ax, bz - az);
        let len2 = dx * dx + dz * dz;
        let (mut distance, mut height) = ([0.0; N], [ay; N]);
        if len2 > 0.0 {
            for lane in 0..N {
                let x = xs[lane];
                let t = ((x - ax) * dx + (z - az) * dz) / len2;
                let (mid_x, mid_z, mid_h) = (ax + dx * t, az + dz * t, ay + (by - ay) * t);
                let (qx, qz, h) = if t <= 0.0 {
                    (ax, az, ay)
                } else if t >= 1.0 {
                    (bx, bz, by)
                } else {
                    (mid_x, mid_z, mid_h)
                };
                let (ex, ez) = (x - qx, z - qz);
                distance[lane] = (ex * ex + ez * ez).sqrt();
                height[lane] = h;
            }
        } else {
            for lane in 0..N {
                let (ex, ez) = (xs[lane] - ax, z - az);
                distance[lane] = (ex * ex + ez * ez).sqrt();
            }
        }
        (distance, height)
    }
    /// [`Self::at_lanes`] at four points `(xs[l], z)` on `wide::f64x4` (`TERRAIN-14`): every
    /// lane step is the scalar expression on the same operands as one vector operation (`wide`
    /// fuses no multiply-add, and add, subtract, multiply, divide and square root are correctly
    /// rounded per lane on every target), the clamps compares and selects, so each lane equals
    /// `at` bitwise. `O(1)`.
    #[inline(always)]
    pub(super) fn at_four(&self, xs: f64x4, z: f64) -> (f64x4, f64x4) {
        let [ax, ay, az] = self.a;
        let [bx, by, bz] = self.b;
        let (dx, dz) = (bx - ax, bz - az);
        let len2 = dx * dx + dz * dz;
        if len2 > 0.0 {
            let t = ((xs - ax) * dx + (z - az) * dz) / len2;
            let (at_a, at_b) = (t.cmp_le(f64x4::ZERO), t.cmp_ge(f64x4::ONE));
            // `a` where `t <= 0`, else `b` where `t >= 1`, else the point at `t`.
            let clamp = |a: f64, b: f64, mid: f64x4| {
                at_a.blend(f64x4::splat(a), at_b.blend(f64x4::splat(b), mid))
            };
            let qx = clamp(ax, bx, f64x4::splat(ax) + f64x4::splat(dx) * t);
            let qz = clamp(az, bz, f64x4::splat(az) + f64x4::splat(dz) * t);
            let h = clamp(ay, by, f64x4::splat(ay) + f64x4::splat(by - ay) * t);
            let (ex, ez) = (xs - qx, f64x4::splat(z) - qz);
            ((ex * ex + ez * ez).sqrt(), h)
        } else {
            let (ex, ez) = (xs - ax, z - az);
            ((ex * ex + ez * ez).sqrt(), f64x4::splat(ay))
        }
    }
}

/// The segment from `a` to `b` (world `[x, height, z]`) at the world XZ point `(x, z)`, in
/// `f64` with exact clamps: the nearest point is `a` or `b` itself where the projection
/// parameter leaves `[0, 1]`. Seams and material edges share it, and with it the nearest order.
pub(super) fn segment_at(a: [f64; 3], b: [f64; 3], x: f64, z: f64) -> SeamAt {
    let [ax, ay, az] = a;
    let [bx, by, bz] = b;
    let (dx, dz) = (bx - ax, bz - az);
    let len2 = dx * dx + dz * dz;
    let (qx, qz, h, cross) = if len2 > 0.0 {
        let t = ((x - ax) * dx + (z - az) * dz) / len2;
        // `|(b - a) x (p - a)|`: over the length, the distance to the seam's line.
        let cross = (dx * (z - az) - dz * (x - ax)).abs();
        if t <= 0.0 {
            (ax, az, ay, cross)
        } else if t >= 1.0 {
            (bx, bz, by, cross)
        } else {
            (ax + dx * t, az + dz * t, ay + (by - ay) * t, cross)
        }
    } else {
        (ax, az, ay, 0.0)
    };
    let (ex, ez) = (x - qx, z - qz);
    SeamAt {
        distance: (ex * ex + ez * ez).sqrt(),
        height: h,
        cross,
        len2,
    }
}

/// One seam evaluated at a point.
#[derive(Clone, Copy, Debug)]
pub(super) struct SeamAt {
    // Distance from the point to the nearest point of the seam, in XZ.
    pub(super) distance: f64,
    // Seam height at the nearest point.
    pub(super) height: f64,
    // `|(b - a) x (p - a)|` and the squared length, for the line distance, which only a tie in
    // distance reads.
    cross: f64,
    len2: f64,
}

impl SeamAt {
    /// A point at `distance` from something whose line there it lies `line` metres off (an arc's
    /// tangent, `paving_edges.rs`), at height 0.
    pub(super) fn of_line(distance: f64, line: f64) -> Self {
        Self { distance, height: 0.0, cross: line, len2: 1.0 }
    }

    // Distance from the point to the seam's line (0 for a seam of zero length): the
    // pseudo-normal tie-break at a shared vertex.
    fn line_distance(&self) -> f64 {
        if self.len2 > 0.0 {
            self.cross / self.len2.sqrt()
        } else {
            0.0
        }
    }

    /// The nearest-seam total order with the seam index (window order is key order): smaller
    /// distance, then the larger distance to the seam's line, then the smaller key. Exact
    /// comparisons, no tolerance.
    pub(super) fn nearer_than(&self, index: u32, other: &SeamAt, other_index: u32) -> bool {
        if self.distance != other.distance {
            return self.distance < other.distance;
        }
        let (line, other_line) = (self.line_distance(), other.line_distance());
        if line != other_line {
            return line > other_line;
        }
        index < other_index
    }
}

/// The road seams whose XZ bounds touch `rect`, in window order ([`Seam::order`]), unique by
/// key: the grounded outer-chain segments of the roadbed
/// ([`RoadbedSystem::for_each_grounded_seam_in_bounds`]), each retained where its piece is a
/// tunnel's approach. `O(P log P + S log S)` for the pieces and segments met; the scratch
/// buffers are reused.
pub(super) fn gather_road_seams(
    roadbed: &RoadbedSystem,
    rect: [f64; 4],
    scratch: &mut SeamScratch,
    out: &mut Vec<Seam>,
) {
    out.clear();
    roadbed.for_each_grounded_seam_in_bounds(rect, &mut scratch.pieces, |[a, b], retained| {
        out.push(Seam {
            retained,
            ..road_seam(a, b)
        })
    });
    out.sort_unstable_by_key(Seam::order);
    out.dedup_by_key(|seam| seam.key());
}

/// A road seam from two roadbed points, not retained.
pub(super) fn road_seam(a: RoadVec3, b: RoadVec3) -> Seam {
    Seam {
        a: a.to_array(),
        b: b.to_array(),
        kind: SeamKind::Road,
        retained: false,
    }
}

/// The wall seams whose XZ bounds touch `rect`, sorted by key: the wall-run segments of the
/// grounded pieces the preceding [`gather_road_seams`] over a rectangle holding `rect` found
/// ([`RoadbedSystem::wall_seams_in_bounds`]), and per seam in `bottoms` the abutment face's
/// bottom edge below its ends where it crosses a bridge's mouth (the abutment band).
/// `O(V + S log S)` for the pieces' wall-run vertices and the segments kept.
pub(super) fn gather_wall_seams(
    roadbed: &RoadbedSystem,
    rect: [f64; 4],
    scratch: &mut SeamScratch,
    (out, bottoms): (&mut Vec<Seam>, &mut Vec<Option<[f64; 2]>>),
) {
    roadbed.wall_seams_in_bounds(rect, &scratch.pieces, &mut scratch.walls);
    out.clear();
    out.extend(scratch.walls.iter().map(|wall| {
        let [a, b] = wall.points;
        Seam {
            kind: SeamKind::Wall,
            ..road_seam(a, b)
        }
    }));
    bottoms.clear();
    bottoms.extend(scratch.walls.iter().map(|wall| wall.abutment_bottom));
}

/// Reused buffers of [`gather_road_seams`] and [`gather_wall_seams`].
#[derive(Default)]
pub(super) struct SeamScratch {
    pub(super) pieces: Vec<PieceId>,
    walls: Vec<WallSegment>,
}
