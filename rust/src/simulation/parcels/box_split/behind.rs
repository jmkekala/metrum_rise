// SPDX-License-Identifier: GPL-3.0-or-later

//! Test 7 of a piece (`docs/parcels.md` section 8.5; round S3, fix C of section 20.24): the
//! land of a piece farther than the reach and 5 m from its own street frontage.
//!
//! A piece's street edges lay the shapes of section 3.5, step 2 (an apron each, the triangles
//! of turns, quarter circles where a run of frontage stops), [`BEHIND_REACH_MM`] deep, as the
//! claim of zoning by frontage lays them; what of the piece lies outside their union is behind
//! its reach. The review's sweep measures the same (`frontage/tests/review.rs`, `measure`).

use super::super::blocks::overlay::difference;
use super::super::blocks::{APRON_DEPTH_MM, claim_shapes};
use super::super::geom::{cross, dot, len2, sub, twice_area};
use super::super::types::{BlockInput, EdgeKind, NO_SIDE, Point, StreetSide};

/// How far from its own frontage a piece's land may lie: the reach of section 3.10 and 5 m.
pub(super) const BEHIND_REACH_MM: i64 = APRON_DEPTH_MM + 5_000;

/// The buffers of [`behind`], kept between pieces.
#[derive(Default)]
pub(super) struct BehindScratch {
    input: Option<BlockInput>,
    shapes: Vec<Vec<Point>>,
    // the bound's: the convex regions, the fragments of this and the next generation (a run of
    // `points` each), and the clip's two buffers
    regions: Vec<Region>,
    points: [Vec<[f64; 2]>; 2],
    fragments: [Vec<Fragment>; 2],
    clip: [Vec<[f64; 2]>; 2],
}

// A convex region the claim covers (to its millimetre rounding): `half` its half-planes
// `a x + b y <= c`, `count` of them used, `bbox` its extent, `slop` twice the area of a strip
// 2 mm wide along its far sides, which bounds what the rounding of the claim's shapes and of the
// overlay may leave of it uncovered.
struct Region {
    half: [[f64; 3]; 4],
    count: usize,
    bbox: [f64; 4],
    slop: f64,
    key: (std::cmp::Reverse<i128>, usize),
}

// A run of the fragment buffer, its extent and twice its area.
#[derive(Clone, Copy)]
struct Fragment {
    start: usize,
    len: usize,
    bbox: [f64; 4],
    area: f64,
}

// The most fragment vertices the bound keeps before it leaves the piece to the overlay.
const MOST_FRAGMENT_POINTS: usize = 2_048;

// Fragments of twice this area (mm2) or less are dropped, their area added to the slop.
const DROPPED_TWICE_AREA: f64 = 1_000.0;

// Twice the area (mm2) of every other rounding: 2 m2.
const ROUNDING_TWICE_AREA: f64 = 4.0e6;

// The points of `src` with `a x + b y <= c` (Sutherland-Hodgman against one half-plane), into
// `out`. The result's winding is the source's within the half-plane, so its signed area is that
// of the source's part there, whatever the source's shape. `O(n)`.
fn clip_half(src: &[[f64; 2]], h: [f64; 3], out: &mut Vec<[f64; 2]>) {
    out.clear();
    let Some(&last) = src.last() else {
        return;
    };
    let f = |p: [f64; 2]| h[0] * p[0] + h[1] * p[1] - h[2];
    let cut = |p: [f64; 2], q: [f64; 2], fp: f64, fq: f64| {
        let t = fp / (fp - fq);
        [p[0] + t * (q[0] - p[0]), p[1] + t * (q[1] - p[1])]
    };
    let (mut prev, mut fp) = (last, f(last));
    for &cur in src {
        let fc = f(cur);
        if fc <= 0.0 {
            if fp > 0.0 {
                out.push(cut(prev, cur, fp, fc));
            }
            out.push(cur);
        } else if fp <= 0.0 {
            out.push(cut(prev, cur, fp, fc));
        }
        (prev, fp) = (cur, fc);
    }
}

fn twice_area_f(p: &[[f64; 2]]) -> f64 {
    let n = p.len();
    (0..n)
        .map(|i| {
            let (a, b) = (p[i], p[(i + 1) % n]);
            a[0] * b[1] - a[1] * b[0]
        })
        .sum()
}

fn bbox_f(p: &[[f64; 2]]) -> [f64; 4] {
    p.iter()
        .fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, v| {
            [
                b[0].min(v[0]),
                b[1].min(v[1]),
                b[2].max(v[0]),
                b[3].max(v[1]),
            ]
        })
}

fn apart(a: &[f64; 4], b: &[f64; 4]) -> bool {
    a[2] < b[0] || b[2] < a[0] || a[3] < b[1] || b[3] < a[1]
}

// The half-plane on the left of the line from `s` to `t`.
fn left_of(s: [f64; 2], t: [f64; 2]) -> [f64; 3] {
    let d = [t[0] - s[0], t[1] - s[1]];
    [d[1], -d[0], d[1] * s[0] - d[0] * s[1]]
}

// The convex regions of the claim of the piece `p` (counter-clockwise, land on the left; the
// first vertex at the origin): each street edge's slab (its apron) and, where two street edges
// meet with the land turning away from the road, the triangle between their aprons
// (`blocks::large::corner_triangle`). Quarter circles are left out: the bound is only weaker.
// Ordered longest edge first, its triangle after it.
fn claim_regions(p: &[[f64; 2]], street: &[bool], depth: f64, out: &mut Vec<Region>) {
    out.clear();
    let n = p.len();
    let unit_left = |i: usize| {
        let (a, b) = (p[i], p[(i + 1) % n]);
        let e = [b[0] - a[0], b[1] - a[1]];
        let l = e[0].hypot(e[1]);
        ([e[0] / l, e[1] / l], [-e[1] / l, e[0] / l], l)
    };
    for i in (0..n).filter(|&i| street[i]) {
        let (a, b) = (p[i], p[(i + 1) % n]);
        let (e, nl, l) = unit_left(i);
        if l == 0.0 {
            continue;
        }
        let (fa, fb) = (
            [a[0] + depth * nl[0], a[1] + depth * nl[1]],
            [b[0] + depth * nl[0], b[1] + depth * nl[1]],
        );
        let dot = |u: [f64; 2], v: [f64; 2]| u[0] * v[0] + u[1] * v[1];
        let len2 = {
            let d = [b[0] - a[0], b[1] - a[1]];
            (dot(d, d) as i128).max(0)
        };
        out.push(Region {
            half: [
                [-e[0], -e[1], -dot(e, a)],
                [e[0], e[1], dot(e, b)],
                [-nl[0], -nl[1], -dot(nl, a)],
                [nl[0], nl[1], dot(nl, a) + depth],
            ],
            count: 4,
            bbox: bbox_f(&[a, b, fa, fb]),
            slop: 4.0 * (l + 2.0 * depth),
            key: (std::cmp::Reverse(len2), 2 * i),
        });
        // the triangle at `b` between this edge's apron and the next street edge's, where the
        // ring turns right there (the land's corner is reflex)
        let j = (i + 1) % n;
        if !street[j] {
            continue;
        }
        let (e2, nl2, l2) = unit_left(j);
        if l2 == 0.0 || e[0] * e2[1] - e[1] * e2[0] >= 0.0 {
            continue;
        }
        let tri = [
            b,
            [b[0] + depth * nl[0], b[1] + depth * nl[1]],
            [b[0] + depth * nl2[0], b[1] + depth * nl2[1]],
        ];
        // counter-clockwise; none where the two normals are one
        let turn = twice_area_f(&tri);
        if turn.abs() < 1.0 {
            continue;
        }
        let tri = if turn > 0.0 {
            tri
        } else {
            [tri[0], tri[2], tri[1]]
        };
        out.push(Region {
            half: [
                left_of(tri[0], tri[1]),
                left_of(tri[1], tri[2]),
                left_of(tri[2], tri[0]),
                [0.0, 0.0, 0.0],
            ],
            count: 3,
            bbox: bbox_f(&tri),
            slop: 4.0 * 3.0 * depth,
            key: (std::cmp::Reverse(len2), 2 * i + 1),
        });
    }
    out.sort_unstable_by_key(|r| r.key);
}

// Whether the piece `points` provably has at most a twentieth of `area` (twice an area, the
// piece's own, holes taken out) farther than `depth` from its street edges, without an overlay:
// the piece less the claim's convex regions (`claim_regions`), kept as fragments cut by one
// half-plane at a time, plus every rounding's slop, is at most that. `false` leaves the piece
// to the overlay, which decides exactly; the bound is never below what the overlay finds, so
// the decision is the overlay's. `O(r f)` for `r` regions and `f` fragment vertices, at most
// `MOST_FRAGMENT_POINTS`.
fn clear_by_bound(
    points: &[Point],
    street: &[bool],
    depth: i64,
    area: i128,
    scratch: &mut BehindScratch,
) -> bool {
    let limit = area as f64 / 20.0;
    let o = points[0];
    let [pts, next_pts] = &mut scratch.points;
    let [frags, next_frags] = &mut scratch.fragments;
    let [buf, out] = &mut scratch.clip;
    pts.clear();
    pts.extend(
        points
            .iter()
            .map(|v| [(v[0] - o[0]) as f64, (v[1] - o[1]) as f64]),
    );
    let perimeter: f64 = (0..pts.len())
        .map(|i| {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            (b[0] - a[0]).hypot(b[1] - a[1])
        })
        .sum();
    let mut slop = ROUNDING_TWICE_AREA + 4.0 * perimeter;
    let whole = twice_area_f(pts);
    frags.clear();
    frags.push(Fragment {
        start: 0,
        len: pts.len(),
        bbox: bbox_f(pts),
        area: whole,
    });
    claim_regions(pts, street, depth as f64, &mut scratch.regions);
    for region in &scratch.regions {
        slop += region.slop;
        next_pts.clear();
        next_frags.clear();
        let mut left = 0.0;
        for f in frags.iter() {
            let src = &pts[f.start..f.start + f.len];
            if apart(&f.bbox, &region.bbox) {
                next_frags.push(Fragment {
                    start: next_pts.len(),
                    ..*f
                });
                next_pts.extend_from_slice(src);
                left += f.area;
                continue;
            }
            // the fragment less the region: its part outside each half-plane in turn, within
            // the ones before
            buf.clear();
            buf.extend_from_slice(src);
            for h in &region.half[..region.count] {
                clip_half(buf, [-h[0], -h[1], -h[2]], out);
                let a = twice_area_f(out);
                if out.len() >= 3 && a > DROPPED_TWICE_AREA {
                    next_frags.push(Fragment {
                        start: next_pts.len(),
                        len: out.len(),
                        bbox: bbox_f(out),
                        area: a,
                    });
                    next_pts.extend_from_slice(out);
                    left += a;
                } else {
                    slop += a.abs();
                }
                clip_half(buf, *h, out);
                std::mem::swap(buf, out);
                if buf.len() < 3 {
                    break;
                }
            }
        }
        std::mem::swap(pts, next_pts);
        std::mem::swap(frags, next_frags);
        if left + slop <= limit {
            return true;
        }
        if pts.len() > MOST_FRAGMENT_POINTS {
            return false;
        }
    }
    false
}

// Whether every vertex of `points` lies in the slab of the street edge `i`: along the edge
// within its extent, and on the land's side (the ring runs counter-clockwise, the land on the
// edge's left) at most `depth` from its line. The slab is convex, so the whole piece lies in
// it, and within `depth` of that edge. The edge's apron covers the slab to within its
// millimetre rounding (`blocks::large::apron_reach`): what the overlay could find outside it is
// a sliver of under a millimetre along the slab's sides, never 5 % of a piece that passed test
// 2. `O(n)`.
fn in_one_slab(points: &[Point], i: usize, depth: i64) -> bool {
    let n = points.len();
    let a = points[i];
    let e = sub(points[(i + 1) % n], a);
    let l2 = len2(e);
    let reach2 = i128::from(depth) * i128::from(depth) * l2;
    points.iter().all(|&v| {
        let (t, h) = (dot(e, sub(v, a)), cross(e, sub(v, a)));
        (0..=l2).contains(&t) && h >= 0 && h * h <= reach2
    })
}

/// Twice the area of the piece `points` (a counter-clockwise ring) farther than `depth` from
/// its edges flagged in `street`, and whether an overlay was made; `None` when the overlay is
/// out of range. `area` is twice the piece's area, holes taken out.
///
/// Zero without an overlay when the piece lies in the slab of its longest street edge
/// (`in_one_slab`, `O(n)`) or when a bound shows the land behind at most a twentieth of `area`
/// (`clear_by_bound`); else the shapes of its frontage (`O(n)`) and one overlay,
/// `O((n + s) log (n + s))` for its `n` vertices and the `s` vertices of the shapes.
pub(super) fn behind(
    points: &[Point],
    street: &[bool],
    depth: i64,
    area: i128,
    scratch: &mut BehindScratch,
) -> Option<(i128, bool)> {
    let n = points.len();
    // the longest street edge; of equals the first
    let longest = (0..n).filter(|&i| street[i]).max_by_key(|&i| {
        (
            len2(sub(points[(i + 1) % n], points[i])),
            std::cmp::Reverse(i),
        )
    });
    if longest.is_some_and(|i| in_one_slab(points, i, depth))
        || clear_by_bound(points, street, depth, area, scratch)
    {
        return Some((0, false));
    }
    let input = scratch.input.get_or_insert_with(|| BlockInput {
        corners: Vec::new(),
        key: 0,
        outline: Vec::new(),
        edge_kind: Vec::new(),
        edge_side: Vec::new(),
        sides: vec![StreetSide {
            start_key: 0,
            end_key: 0,
            dead_end: false,
            rim: None,
        }],
        built: Vec::new(),
    });
    // the piece as a block whose street edges are its frontage and every other edge land, so a
    // run of frontage stops with a quarter circle wherever it meets a cut or a land edge
    input.outline.clear();
    input.outline.extend_from_slice(points);
    input.edge_kind.clear();
    input.edge_side.clear();
    for &s in street {
        input
            .edge_kind
            .push(if s { EdgeKind::Street } else { EdgeKind::Land });
        input.edge_side.push(if s { 0 } else { NO_SIDE });
    }
    scratch.shapes.clear();
    claim_shapes(input, &[], depth, &mut scratch.shapes);
    let out = difference(
        points[0],
        std::slice::from_ref(&input.outline),
        &scratch.shapes,
    )?;
    let area = out
        .iter()
        .map(|s| twice_area(&s.outer) + s.holes.iter().map(|h| twice_area(h)).sum::<i128>())
        .sum();
    Some((area, true))
}
