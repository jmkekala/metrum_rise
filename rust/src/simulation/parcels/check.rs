// SPDX-License-Identifier: GPL-3.0-or-later

//! The kernel's own checker: the exact tests of [`geom`](super::geom) applied to a block's
//! finished result (`docs/parcels.md` section 13, item 1).
//!
//! It is the first of two independent checks. The second,
//! `slab_check`, shares no code with this file or with `geom`.

use super::geom::{
    cross, dot, inside_land, is_simple, len2, polygons_overlap, round_len, sub, twice_area,
};
use super::rect::{RectScratch, rect_any, rect_fit, rect_fit_rim};
use super::types::{Block, EdgeKind, Parcel, ParcelKind, Point, Profile};

/// What the checker found wrong in one block's result. All zero for a valid result.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Violations {
    /// Pairs of free parcels that share area.
    pub overlap: u32,
    /// Pairs of a free and a built parcel that share area.
    pub built_overlap: u32,
    /// Pairs of two built parcels that share area. This is a fault of the input, not of the
    /// split, and is not part of [`Violations::total`].
    pub built_pairs: u32,
    /// Parcels, free or built, that are not inside the land.
    pub outside: u32,
    /// Parcels, free or built, whose polygon has fewer than three vertices, is not simple or
    /// does not run counter-clockwise with positive area.
    pub bad_polygon: u32,
    /// Free parcels with too little street frontage: under the building rectangle's width, or
    /// under the drive width at a dead end and on a turning circle's rim.
    pub frontage: u32,
    /// Free parcels in which the building rectangle does not fit: at the parcel's street
    /// frontage by geometry, or anywhere in the parcel at a dead end.
    pub rectangle: u32,
    /// The first pair that shares area, as indices into the checked list.
    pub first_overlap: Option<(u32, u32)>,
}

impl Violations {
    /// Every fault of the split's own result: all counts but [`Violations::built_pairs`].
    pub fn total(&self) -> u32 {
        self.overlap
            + self.built_overlap
            + self.outside
            + self.bad_polygon
            + self.frontage
            + self.rectangle
    }
}

/// Marks the edges of a polygon that are street frontage by geometry: `flags[i]` is set when
/// edge `i` (vertex `i` to vertex `i + 1`) has both ends within the extent of one street edge
/// of the block (`0 <= dot <= |edge|^2`), on that edge's line or left of it by at most the
/// lattice rounding (`cross >= 0`, `cross^2 <= 2 |edge|^2`), and runs the same way.
///
/// `flags` is cleared and refilled, so a caller can keep one buffer. `O(n s)` for `n` polygon
/// vertices and `s` street edges; a street edge whose box is more than 2 mm from the polygon's
/// box is passed over after `O(1)`.
///
/// A turning circle's rim ([`Block::on_rim`]) is frontage only of a polygon that has none on any
/// other street (`ROAD-149`, round CL2): a wedge lot fronts on the rim, and a street's last parcel
/// that runs along the rim is judged by its street. In a block without a rim that costs one pass
/// over the sides of a polygon without frontage.
pub fn frontage_flags(block: &Block, polygon: &[Point], flags: &mut Vec<bool>) {
    let street = |e: usize| block.edge_kinds()[e] == EdgeKind::Street && !block.on_rim(e);
    edge_flags(block, polygon, street, flags);
    if !flags.contains(&true) && block.sides().iter().any(|s| s.rim.is_some()) {
        edge_flags(block, polygon, |e| block.on_rim(e), flags);
    }
}

/// The frontage a building is placed with on the split's own free parcel `polygon` of kind `kind`:
/// a turning circle's rim alone for a lot on it (`ROAD-149`), whatever other street it reaches;
/// else [`frontage_flags`]. `flags` is refilled. The cost of one pass.
pub fn lot_flags(block: &Block, kind: ParcelKind, polygon: &[Point], flags: &mut Vec<bool>) {
    if kind == ParcelKind::Rim {
        edge_flags(block, polygon, |e| block.on_rim(e), flags);
    } else {
        frontage_flags(block, polygon, flags);
    }
}

/// Whether the building rectangle `w` by `d` fits the split's own free parcel `polygon` of kind
/// `kind`: anywhere in it at a dead end ([`rect_any`]); on a turning circle's rim against the rim
/// alone, whatever other street the parcel reaches ([`rect_fit_rim`]); else at its street frontage
/// by geometry ([`frontage_flags`], [`rect_fit`]). The cost of those; `flags` is refilled but at a
/// dead end.
pub(super) fn rectangle_fits(
    block: &Block,
    kind: ParcelKind,
    polygon: &[Point],
    (w, d): (i64, i64),
    flags: &mut Vec<bool>,
    scratch: &mut RectScratch,
) -> bool {
    match kind {
        ParcelKind::DeadEnd => rect_any(polygon, w, d, scratch).is_some(),
        ParcelKind::Rim => {
            lot_flags(block, kind, polygon, flags);
            rect_fit_rim(polygon, flags, w, d, scratch).is_some()
        }
        ParcelKind::Strip | ParcelKind::Box | ParcelKind::Built => {
            frontage_flags(block, polygon, flags);
            rect_fit(polygon, flags, w, d, scratch).is_some()
        }
    }
}

/// [`frontage_flags`] against the block's street edges and its curb returns: the edges of a
/// polygon that lie on the road's edge, where a generated plot's border row stands 750 mm in
/// (`docs/parcels.md` section 21.3, step 8, round P13d). The same bounds.
pub fn road_edge_flags(block: &Block, polygon: &[Point], flags: &mut Vec<bool>) {
    let road = |e: usize| block.edge_kinds()[e] != EdgeKind::Land;
    edge_flags(block, polygon, road, flags);
}

// The edges of `polygon` on an outline edge that `takes` takes, by the test of
// `frontage_flags`.
fn edge_flags(
    block: &Block,
    polygon: &[Point],
    takes: impl Fn(usize) -> bool,
    flags: &mut Vec<bool>,
) {
    let m = polygon.len();
    flags.clear();
    flags.resize(m, false);
    let (mut lo, mut hi) = ([i64::MAX; 2], [i64::MIN; 2]);
    for q in polygon {
        for c in 0..2 {
            lo[c] = lo[c].min(q[c]);
            hi[c] = hi[c].max(q[c]);
        }
    }
    let outline = block.outline();
    let n = outline.len();
    for e in 0..n {
        if !takes(e) {
            continue;
        }
        let (u, w) = (outline[e], outline[(e + 1) % n]);
        // a frontage edge lies within the lattice rounding of its street edge, so a street
        // edge further than 2 mm from the polygon's box can hold none
        if u[0].min(w[0]) > hi[0] + 2
            || u[0].max(w[0]) < lo[0] - 2
            || u[1].min(w[1]) > hi[1] + 2
            || u[1].max(w[1]) < lo[1] - 2
        {
            continue;
        }
        let d = sub(w, u);
        let l2 = len2(d);
        let on = |p: Point| {
            let c = cross(d, sub(p, u));
            let t = dot(sub(p, u), d);
            c >= 0 && c * c <= 2 * l2 && t >= 0 && t <= l2
        };
        for i in 0..m {
            if flags[i] {
                continue;
            }
            let (a, b) = (polygon[i], polygon[(i + 1) % m]);
            if dot(sub(b, a), d) > 0 && on(a) && on(b) {
                flags[i] = true;
            }
        }
    }
}

/// The street frontage of a polygon by geometry, in millimetres: the sum of the lengths of its
/// frontage edges ([`frontage_flags`]), each rounded to the nearest millimetre.
pub fn frontage_length(polygon: &[Point], flags: &[bool]) -> i64 {
    let m = polygon.len();
    (0..m)
        .filter(|&i| flags[i])
        .map(|i| round_len(len2(sub(polygon[(i + 1) % m], polygon[i]))))
        .sum()
}

/// Checks one block's result with the exact tests.
///
/// `parcels` is the split's output for `block` cut with `profile`; it may list the block's
/// built parcels too (kind [`ParcelKind::Built`]). Per parcel: the polygon is simple and
/// counter-clockwise, and inside the land. Per free parcel: its street frontage, and the
/// building rectangle (`docs/parcels.md` section 6) at its frontage by geometry, or anywhere in
/// it at a dead end. Per pair: no shared area.
///
/// Frontage is read as the kernel states it for a strips parcel (`front_end - front_start`,
/// the length along its side) and by geometry for a box-split parcel; the least frontage is
/// the profile's rectangle width, or its drive width at a dead end and on a turning circle's rim.
///
/// `O(k^2 + sum of the exact tests)` for `k` parcels: every pair is compared, at `O(1)` when
/// their boxes are apart. A checker for tests and audits, not for a frame path.
pub fn check_parcels(block: &Block, profile: &Profile, parcels: &[Parcel]) -> Violations {
    let mut v = Violations::default();
    let land = block.outline();
    let mut flags = Vec::new();
    let mut scratch = RectScratch::default();
    let (w, d) = (profile.rect_width, profile.rect_depth);
    for p in parcels {
        if p.polygon.len() < 3 || !is_simple(&p.polygon) || twice_area(&p.polygon) <= 0 {
            v.bad_polygon += 1;
        }
        if !inside_land(land, &p.polygon) {
            v.outside += 1;
        }
        let (have, need) = match p.kind {
            ParcelKind::Built => continue,
            ParcelKind::Strip => (p.front_end - p.front_start, profile.rect_width),
            ParcelKind::DeadEnd | ParcelKind::Rim => {
                (p.front_end - p.front_start, profile.drive_width)
            }
            ParcelKind::Box => {
                frontage_flags(block, &p.polygon, &mut flags);
                (frontage_length(&p.polygon, &flags), profile.rect_width)
            }
        };
        if have < need {
            v.frontage += 1;
        }
        // the building rectangle, with the frontage found from the outline's street edges alone
        if !rectangle_fits(block, p.kind, &p.polygon, (w, d), &mut flags, &mut scratch) {
            v.rectangle += 1;
        }
    }
    for i in 0..parcels.len() {
        for j in i + 1..parcels.len() {
            let (a, b) = (&parcels[i], &parcels[j]);
            if a.polygon.len() < 3
                || b.polygon.len() < 3
                || !polygons_overlap(&a.polygon, &b.polygon)
            {
                continue;
            }
            match (a.kind == ParcelKind::Built, b.kind == ParcelKind::Built) {
                (false, false) => v.overlap += 1,
                (true, true) => v.built_pairs += 1,
                _ => v.built_overlap += 1,
            }
            v.first_overlap.get_or_insert((i as u32, j as u32));
        }
    }
    v
}
