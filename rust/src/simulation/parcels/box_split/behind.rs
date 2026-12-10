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
/// out of range.
///
/// Zero without an overlay when the piece lies in the slab of its longest street edge
/// (`in_one_slab`, `O(n)`); else the shapes of its frontage (`O(n)`) and one overlay,
/// `O((n + s) log (n + s))` for its `n` vertices and the `s` vertices of the shapes.
pub(super) fn behind(
    points: &[Point],
    street: &[bool],
    depth: i64,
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
    if longest.is_some_and(|i| in_one_slab(points, i, depth)) {
        return Some((0, false));
    }
    let input = scratch.input.get_or_insert_with(|| BlockInput {
        key: 0,
        outline: Vec::new(),
        edge_kind: Vec::new(),
        edge_side: Vec::new(),
        sides: vec![StreetSide {
            start_key: 0,
            end_key: 0,
            dead_end: false,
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
