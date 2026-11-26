// SPDX-License-Identifier: GPL-3.0-or-later

//! Canonical square lattice geometry and exact positive-area convex footprint predicates.

use crate::simulation::network::roadbed::SIDEWALK_CORNER_RADIUS_M;
use glam::DVec2;
use serde::{Deserialize, Serialize};

// Match the road overlay's micrometre coordinate grid. Integer SAT uses i128 products so
// city coordinates never lose their small separating gaps to floating point cancellation.
const COORDINATE_SCALE: f64 = 1_000_000.0;
const DIRECTION_SCALE: f64 = 1_000_000_000_000.0;
const MAX_COORDINATE_M: f64 = 1_000_000_000.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
struct FrameKey {
    axis: [i64; 2],
    phase: [i64; 2],
    cell_micrometres: i64,
}

/// Canonical orientation and phase shared by aligned road-side cell groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub(crate) struct GridFrame {
    key: FrameKey,
}

/// Derived basis and metric phase reused while visiting one block; never persistent authority.
pub(super) struct FrameGeometry {
    axis: DVec2,
    normal: DVec2,
    cell: f64,
    phase: DVec2,
}

/// World XZ query envelope; exact footprint tests follow spatial candidate lookup.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CellBounds {
    /// Inclusive minimum world coordinates.
    pub(crate) min: DVec2,
    /// Inclusive maximum world coordinates.
    pub(crate) max: DVec2,
}

impl CellBounds {
    /// Computes the enclosing world envelope without allocating geometry.
    pub(crate) fn from_points(points: impl IntoIterator<Item = DVec2>) -> Self {
        let mut bounds = Self {
            min: DVec2::splat(f64::INFINITY),
            max: DVec2::splat(f64::NEG_INFINITY),
        };
        for point in points {
            bounds.min = bounds.min.min(point);
            bounds.max = bounds.max.max(point);
        }
        bounds
    }

    /// Expands all four sides by the requested nonnegative world distance.
    pub(crate) fn expanded(self, margin: f64) -> Self {
        Self {
            min: self.min - DVec2::splat(margin),
            max: self.max + DVec2::splat(margin),
        }
    }

    /// Includes boundary contact; callers distinguish it from interior overlap when necessary.
    pub(crate) fn intersects(self, other: Self) -> bool {
        self.min.cmple(other.max).all() && self.max.cmpge(other.min).all()
    }

    /// Checks finite ordered bounds before enumerating query chunks.
    pub(crate) fn is_valid(self) -> bool {
        valid_point(self.min) && valid_point(self.max) && self.min.cmple(self.max).all()
    }
}

impl GridFrame {
    /// Validates serialized integer state before it can enter the frame registry: exactly the
    /// keys [`Self::new`] builds. A direction a hair off the second axis rounds its second
    /// component up to the full scale with a first component of at least one (`ROAD-125`: such
    /// a road's saved record did not load); the second axis itself is the first.
    pub(crate) fn is_valid(self) -> bool {
        let key = self.key;
        if !(1..=DIRECTION_SCALE as i64).contains(&key.axis[0])
            || !(0..=DIRECTION_SCALE as i64).contains(&key.axis[1])
            || !(COORDINATE_SCALE as i64..=1_000 * COORDINATE_SCALE as i64)
                .contains(&key.cell_micrometres)
            || key
                .phase
                .iter()
                .any(|&value| value < 0 || value >= key.cell_micrometres)
        {
            return false;
        }
        // Rounding a unit vector componentwise moves its length by at most sqrt(0.5).
        (DVec2::new(key.axis[0] as f64, key.axis[1] as f64).length() - DIRECTION_SCALE).abs()
            <= 0.708
    }

    /// Normalizes quarter-turn-equivalent bases and removes whole-cell translations.
    /// Inputs beyond the supported numeric range or with a degenerate basis are rejected.
    pub(crate) fn new(origin: DVec2, direction: DVec2, cell_m: f64) -> Option<Self> {
        if !valid_point(origin)
            || !direction.is_finite()
            || !direction.length_squared().is_finite()
            || direction.length_squared() < 1e-20
            || !cell_m.is_finite()
            || !(1.0..=1_000.0).contains(&cell_m)
        {
            return None;
        }
        let mut axis = direction.normalize();
        // A square lattice is invariant under quarter turns. Keeping the basis in the
        // first quadrant makes reversed and perpendicular roads identify the same frame.
        for _ in 0..4 {
            if axis.x > 0.0 && axis.y >= 0.0 {
                break;
            }
            axis = DVec2::new(-axis.y, axis.x);
        }
        let mut axis_key = [
            (axis.x * DIRECTION_SCALE).round() as i64,
            (axis.y * DIRECTION_SCALE).round() as i64,
        ];
        if axis_key[0] == 0 {
            axis_key = [axis_key[1], 0];
        }
        let axis = DVec2::new(axis_key[0] as f64, axis_key[1] as f64).normalize();
        let normal = DVec2::new(-axis.y, axis.x);
        let cell = (cell_m * COORDINATE_SCALE).round() as i64;
        let phase = [axis.dot(origin), normal.dot(origin)]
            .map(|value| ((value * COORDINATE_SCALE).round() as i64).rem_euclid(cell));
        Some(Self {
            key: FrameKey {
                axis: axis_key,
                phase,
                cell_micrometres: cell,
            },
        })
    }

    /// Returns the square side length in world metres.
    pub(crate) fn cell_m(self) -> f64 {
        self.key.cell_micrometres as f64 / COORDINATE_SCALE
    }

    /// Rephases an existing basis without independently normalizing its direction again.
    pub(super) fn at_origin(mut self, origin: DVec2) -> Self {
        let (u, v) = self.axes();
        self.key.phase = [u.dot(origin), v.dot(origin)].map(|value| {
            ((value * COORDINATE_SCALE).round() as i64).rem_euclid(self.key.cell_micrometres)
        });
        self
    }

    /// This lattice moved `metres` along basis axis `axis` (0 or 1, as [`Self::axes`] orders
    /// them), on the micrometre phase itself: the other phase keeps its bits, and moving back
    /// gives the frame back exactly. A turn pocket's widened curb reads its base road's frame
    /// moved by the kerb's move (`ROAD-95` round R5d1).
    pub(super) fn moved(mut self, axis: usize, metres: f64) -> Self {
        let delta = (metres * COORDINATE_SCALE).round() as i64;
        self.key.phase[axis] = (self.key.phase[axis] + delta).rem_euclid(self.key.cell_micrometres);
        self
    }

    /// Compares phases only after two sources have explicitly selected the same basis.
    pub(super) fn phase_matches(self, other: Self, precision_m: f64) -> bool {
        if self.key.axis != other.key.axis
            || self.key.cell_micrometres != other.key.cell_micrometres
        {
            return false;
        }
        let delta = self.local(other.world(0.0, 0.0));
        ((delta - delta.round()).abs() * self.cell_m()).max_element() <= precision_m
    }

    /// Returns the canonical orthonormal basis, independent of the road's directed side.
    pub(crate) fn axes(self) -> (DVec2, DVec2) {
        let axis = DVec2::new(self.key.axis[0] as f64, self.key.axis[1] as f64).normalize();
        (axis, DVec2::new(-axis.y, axis.x))
    }

    /// Converts fractional lattice coordinates into world metres before vertex normalization.
    pub(crate) fn world(self, x: f64, y: f64) -> DVec2 {
        let (axis, normal) = self.axes();
        axis * (self.key.phase[0] as f64 / COORDINATE_SCALE + x * self.cell_m())
            + normal * (self.key.phase[1] as f64 / COORDINATE_SCALE + y * self.cell_m())
    }

    /// Converts world metres into fractional coordinates of this lattice.
    pub(crate) fn local(self, point: DVec2) -> DVec2 {
        let (axis, normal) = self.axes();
        (DVec2::new(axis.dot(point), normal.dot(point))
            - DVec2::new(self.key.phase[0] as f64, self.key.phase[1] as f64) / COORDINATE_SCALE)
            / self.cell_m()
    }

    /// Returns the canonical counterclockwise footprint used by both legality and rendering.
    pub(crate) fn corners(self, x: i32, y: i32) -> [DVec2; 4] {
        self.rectangle_corners(f64::from(x), f64::from(y), 1.0, 1.0)
    }

    /// Reuses one normalized basis for a cell, block or lot while evaluating each vertex
    /// independently in lattice coordinates, preserving shared-boundary rounding.
    pub(super) fn rectangle_corners(self, x: f64, y: f64, width: f64, depth: f64) -> [DVec2; 4] {
        self.geometry().rectangle_corners(x, y, width, depth)
    }

    /// Prepares invariant floating-point terms once for a batch of canonical cell footprints.
    pub(super) fn geometry(self) -> FrameGeometry {
        let (axis, normal) = self.axes();
        FrameGeometry {
            axis,
            normal,
            cell: self.cell_m(),
            phase: DVec2::new(self.key.phase[0] as f64, self.key.phase[1] as f64)
                / COORDINATE_SCALE,
        }
    }

    /// Uses closed boundaries; `CellStore` resolves shared-edge picks by stable cell address.
    pub(crate) fn contains(self, x: i32, y: i32, point: DVec2) -> bool {
        convex_contains(&self.corners(x, y), point)
    }
}

impl FrameGeometry {
    /// Evaluates each vertex independently, preserving the canonical shared-boundary arithmetic.
    pub(super) fn rectangle_corners(&self, x: f64, y: f64, width: f64, depth: f64) -> [DVec2; 4] {
        let left = self.phase.x + x * self.cell;
        let right = self.phase.x + (x + width) * self.cell;
        let front = self.phase.y + y * self.cell;
        let back = self.phase.y + (y + depth) * self.cell;
        [
            canonical_point(self.axis * left + self.normal * front),
            canonical_point(self.axis * right + self.normal * front),
            canonical_point(self.axis * right + self.normal * back),
            canonical_point(self.axis * left + self.normal * back),
        ]
    }
}

/// Rejects coordinates outside the finite range supported by canonical integer predicates.
pub(super) fn valid_point(point: DVec2) -> bool {
    point.is_finite() && point.abs().cmple(DVec2::splat(MAX_COORDINATE_M)).all()
}

/// Rounds a world coordinate onto the shared micrometre representation.
pub(super) fn canonical_point(point: DVec2) -> DVec2 {
    let scaled = point * COORDINATE_SCALE;
    DVec2::new(round_half_away(scaled.x), round_half_away(scaled.y)) / COORDINATE_SCALE
}

fn integer_point(point: DVec2) -> [i64; 2] {
    [point.x, point.y].map(|value| round_half_away(value * COORDINATE_SCALE) as i64)
}

// `f64::round` (ties away from zero), bit for bit, without the libm call it lowers to here:
// x86-64-v2 rounds to integers in one instruction only toward zero, nearest-even or the
// infinities. `value - trunc` is exact, zeros keep `trunc`'s sign, NaN and infinities pass
// through. Every corner and overlap test of cell generation rounds eight coordinates.
// The half step is a select, not a branch: whether a coordinate's fraction reaches the half
// follows the data, so a branch on it mispredicted often (`CODE-28`: the curve refresh
// benchmark ran a quarter faster without it). A zero step takes `value`'s sign, which
// `trunc` kept, so adding it leaves `whole` bit for bit, its zero's sign included.
#[inline]
fn round_half_away(value: f64) -> f64 {
    let whole = value.trunc();
    let step = if (value - whole).abs() >= 0.5 { 1.0_f64 } else { 0.0 };
    whole + step.copysign(value)
}

/// Tests convex interiors exactly on the canonical coordinate grid. Boundary contact is legal.
pub(crate) fn interiors_overlap(a: &[DVec2], b: &[DVec2]) -> bool {
    if a.len() < 3 || b.len() < 3 || !a.iter().chain(b).copied().all(valid_point) {
        return false;
    }
    // Repeated lattice and corridor quads need each rounded integer only once. The
    // generic path below retains allocation-free support for larger authored contours.
    if a.len() <= 4 && b.len() <= 4 {
        let convert = |points: &[DVec2]| {
            let mut result = [[0; 2]; 4];
            for (target, &point) in result.iter_mut().zip(points) {
                *target = integer_point(point);
            }
            result
        };
        let (left, right) = (convert(a), convert(b));
        return mapped_interiors_overlap(&left[..a.len()], &right[..b.len()], |point| point);
    }
    mapped_interiors_overlap(a, b, integer_point)
}

/// The area in square metres two counterclockwise convex quadrilaterals share, zero unless
/// their interiors overlap ([`interiors_overlap`]): `b` clipped to each edge of `a`
/// (Sutherland-Hodgman), then the clip's shoelace area, all relative to `a`'s first corner, so
/// city coordinates cost no precision. A fixed sequence of `f64` operations, so equal inputs
/// give bitwise equal areas. `O(1)`, without allocation.
pub(crate) fn convex_overlap_area(a: &[DVec2; 4], b: &[DVec2; 4]) -> f64 {
    if !interiors_overlap(a, b) {
        return 0.0;
    }
    // Each clip adds at most one vertex per input vertex: 4 * 2^4 bounds the last.
    const CAPACITY: usize = 64;
    let origin = a[0];
    let mut polygon = [DVec2::ZERO; CAPACITY];
    let mut clipped = [DVec2::ZERO; CAPACITY];
    for (target, &point) in polygon.iter_mut().zip(b) {
        *target = point - origin;
    }
    let mut len = 4;
    for index in 0..4 {
        let start = a[index] - origin;
        let edge = a[(index + 1) % 4] - origin - start;
        // Positive on the edge's left, the inside of a counterclockwise polygon.
        let side = |point: DVec2| edge.perp_dot(point - start);
        let mut count = 0;
        for current in 0..len {
            let (p, q) = (polygon[(current + len - 1) % len], polygon[current]);
            let (sp, sq) = (side(p), side(q));
            if (sp >= 0.0) != (sq >= 0.0) {
                clipped[count] = p + (q - p) * (sp / (sp - sq));
                count += 1;
            }
            if sq >= 0.0 {
                clipped[count] = q;
                count += 1;
            }
        }
        std::mem::swap(&mut polygon, &mut clipped);
        len = count;
        if len < 3 {
            return 0.0;
        }
    }
    let twice: f64 = (0..len)
        .map(|index| polygon[index].perp_dot(polygon[(index + 1) % len]))
        .sum();
    (twice * 0.5).max(0.0)
}

fn mapped_interiors_overlap<T: Copy>(a: &[T], b: &[T], convert: impl Fn(T) -> [i64; 2]) -> bool {
    for polygon in [a, b] {
        let area: i128 = (0..polygon.len())
            .map(|index| {
                let p = convert(polygon[index]);
                let q = convert(polygon[(index + 1) % polygon.len()]);
                i128::from(p[0]) * i128::from(q[1]) - i128::from(p[1]) * i128::from(q[0])
            })
            .sum();
        if area == 0 {
            return false;
        }
    }
    for polygon in [a, b] {
        for index in 0..polygon.len() {
            let p = convert(polygon[index]);
            let q = convert(polygon[(index + 1) % polygon.len()]);
            let axis = [
                i128::from(p[1]) - i128::from(q[1]),
                i128::from(q[0]) - i128::from(p[0]),
            ];
            if axis == [0, 0] {
                continue;
            }
            let project = |vertices: &[T]| {
                vertices
                    .iter()
                    .fold((i128::MAX, i128::MIN), |(min, max), &point| {
                        let point = convert(point);
                        let value = i128::from(point[0]) * axis[0] + i128::from(point[1]) * axis[1];
                        (min.min(value), max.max(value))
                    })
            };
            let (amin, amax) = project(a);
            let (bmin, bmax) = project(b);
            if amax <= bmin || bmax <= amin {
                return false;
            }
        }
    }
    true
}

// A road boundary and a lattice frontage are normalized independently. The sum of two
// vertex-rounding errors and one phase-rounding error is below four micrometres; direction
// normalization contributes at most 2 / DIRECTION_SCALE times the world coordinate magnitude.
// This uncertainty applies only to road contact, never to cell/cell ownership.
/// Bounds independent road/lattice coordinate and direction rounding over this world extent.
pub(super) fn road_contact_precision(bounds: CellBounds) -> f64 {
    4.0 / COORDINATE_SCALE
        + 2.0 * bounds.min.abs().max(bounds.max.abs()).max_element() / DIRECTION_SCALE
}

/// Includes the two rounded f32 stages used by road subdivision and surface construction.
/// This representation bound applies to road contact only, never cell/cell or site ownership.
pub(super) fn road_source_precision(bounds: CellBounds) -> f64 {
    let scale = bounds
        .min
        .abs()
        .max(bounds.max.abs())
        .max_element()
        .max((bounds.max - bounds.min).length());
    road_contact_precision(bounds) + 2.0 * f64::from(f32::EPSILON) * scale
}

/// Returns the certain interior for compiled-road contact tests, accounting only for the
/// road representation/coordinate rounding bound. Cell ownership uses the full rectangle.
pub(crate) fn road_contact_interior(corners: &[DVec2; 4]) -> [DVec2; 4] {
    let precision = road_source_precision(CellBounds::from_points(*corners));
    let u = (corners[1] - corners[0]).normalize_or_zero() * precision;
    let v = (corners[3] - corners[0]).normalize_or_zero() * precision;
    [
        corners[0] + u + v,
        corners[1] - u + v,
        corners[2] - u - v,
        corners[3] + u - v,
    ]
}

/// A cell's (or a cell lot's) road-contact interior, [`road_contact_interior`] less a right
/// triangle at each corner whose legs run [`SIDEWALK_CORNER_RADIUS_M`] along the two sides
/// (`ZONE-16`, rule 1): a junction's sidewalk rounds the block corner with that radius, so the
/// rounding lies wholly inside the triangle and a corner cell is not refused for it. Any road
/// surface entering beyond a cut still meets the cell. The legs are capped at a quarter of the
/// shorter side, which leaves every footprint of 8 m or more untouched, so the octagon never
/// degenerates. Authored parcels and explicit sites keep the uncut interior. O(1).
pub(crate) fn cell_road_contact_interior(corners: &[DVec2; 4]) -> [[f64; 2]; 8] {
    let inner = road_contact_interior(corners);
    let (u, v) = (inner[1] - inner[0], inner[3] - inner[0]);
    let leg = SIDEWALK_CORNER_RADIUS_M.min(0.25 * u.length().min(v.length()));
    let (cu, cv) = (u.normalize_or_zero() * leg, v.normalize_or_zero() * leg);
    [
        inner[0] + cv,
        inner[0] + cu,
        inner[1] - cu,
        inner[1] + cv,
        inner[2] - cv,
        inner[2] - cu,
        inner[3] + cu,
        inner[3] - cv,
    ]
    .map(|p| [p.x, p.y])
}

fn convex_contains(polygon: &[DVec2; 4], point: DVec2) -> bool {
    if !valid_point(point) {
        return false;
    }
    let point = integer_point(point);
    (0..4).all(|index| {
        let a = integer_point(polygon[index]);
        let b = integer_point(polygon[(index + 1) % 4]);
        (i128::from(b[0]) - i128::from(a[0])) * (i128::from(point[1]) - i128::from(a[1]))
            - (i128::from(b[1]) - i128::from(a[1])) * (i128::from(point[0]) - i128::from(a[0]))
            >= 0
    })
}

/// Tests the complete pointer segment against a square, including boundary contact.
pub(super) fn segment_intersects_cell(corners: &[DVec2; 4], start: DVec2, end: DVec2) -> bool {
    if convex_contains(corners, start) || convex_contains(corners, end) {
        return true;
    }
    let cross = |a: [i64; 2], b: [i64; 2], c: [i64; 2]| {
        (i128::from(b[0]) - i128::from(a[0])) * (i128::from(c[1]) - i128::from(a[1]))
            - (i128::from(b[1]) - i128::from(a[1])) * (i128::from(c[0]) - i128::from(a[0]))
    };
    let a = integer_point(start);
    let b = integer_point(end);
    (0..4).any(|index| {
        let c = integer_point(corners[index]);
        let d = integer_point(corners[(index + 1) % 4]);
        let first = [cross(a, b, c), cross(a, b, d)];
        let second = [cross(c, d, a), cross(c, d, b)];
        let straddles = |v: [i128; 2]| (v[0] <= 0 && v[1] >= 0) || (v[1] <= 0 && v[0] >= 0);
        // Collinear lines can be disjoint; retain the segment envelope test as well.
        straddles(first)
            && straddles(second)
            && (0..2).all(|axis| {
                a[axis].min(b[axis]) <= c[axis].max(d[axis])
                    && c[axis].min(d[axis]) <= a[axis].max(b[axis])
            })
    })
}

#[cfg(test)]
#[test]
fn half_away_rounding_matches_std_bit_for_bit() {
    let ties = [0.5, 1.5, 2.5, 0.49999999999999994, 4503599627370495.5];
    let limits = [1e300, f64::MIN_POSITIVE, f64::INFINITY, f64::MAX];
    let mut values: Vec<f64> = [0.0].iter().chain(&ties).chain(&limits).copied().collect();
    values.extend(values.clone().into_iter().map(|value| -value));
    // Scaled world coordinates with every fractional pattern near the tie.
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    for _ in 0..100_000 {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        let unit = (state >> 11) as f64 / (1_u64 << 53) as f64;
        values.push((unit - 0.5) * 2.0e10);
        values.push(((unit * 1e6).floor() + 0.5) * if state & 1 == 0 { 1.0 } else { -1.0 });
    }
    for value in values {
        let (ours, std) = (round_half_away(value), value.round());
        assert_eq!(ours.to_bits(), std.to_bits(), "{value}");
    }
    assert!(round_half_away(f64::NAN).is_nan());
}
