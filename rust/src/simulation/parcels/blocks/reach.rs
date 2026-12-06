// SPDX-License-Identifier: GPL-3.0-or-later

//! The reach rule (`docs/parcels.md` section 3.10): the land of a deep closed block that the
//! box split is given.
//!
//! When a closed block is cut by the box split, the split is given the block's land within the
//! reach of its street edges: the union of the shapes of section 3.5, step 2 (aprons, the
//! triangles of turns, quarter circles where a frontage stops, curb returns cut to their
//! streets) that every street edge and curb return of the block lays, its dead-end sides
//! included, cut to the block. Where that is the whole block, the block is given as it is, with
//! its own vertices. Otherwise each connected part with a street edge is a **root**: its edges
//! on the block's outline keep their kinds and sides, and every other edge is a land edge (the
//! rear, where the reach ends), on which no parcel fronts. A root that goes round land out of
//! reach is cut as section 3.6 cuts a hole. The strips are always given the whole block, and so
//! is large land, whose parts are made by reach already.
//!
//! A closed block's ring is one loop, so the walks of section 3.5 past curb returns wrap round
//! it. The block does not say which of its land edges is a road end's cap: here every land
//! edge stops a frontage.
//!
//! **Built parcels** (section 9). A root's land is the reach or the built parcels' land: a built
//! parcel that lies partly or wholly outside the reach joins the union, widened by the seam of
//! section 3.5 so that the overlay's rounding cannot cut into it, and the root's edges along it
//! are not thinned. Each built parcel is given to the root it shares area with. One whose land
//! touches no street's reach is in no root and is kept as saved by the caller.

use super::super::geom::{
    Place, bounds, cross, dot, midpoint_in_polygon, point_in_polygon, polygons_overlap, sub,
    twice_area,
};
use super::super::split_block;
use super::super::types::{
    Block, BlockInput, EdgeKind, NO_SIDE, Parcel, Point, Profile, SplitMethod,
};
use super::closed::finish_at;
use super::holes::{Land, LandRing, cut_holes};
use super::keys::root_key;
use super::large::{
    Along, Lookup, PartRing, Piece, cut_return_to_streets, seam_hull, street_shapes,
};
use super::overlay::{Shape, intersection};
use super::{BlockLand, RoadBlock};
use std::borrow::Cow;

/// How narrow a block must be on one of its axes for the early exit: every point of such a
/// block lies within 50 m of its outline.
const NARROW_MM: i64 = 100_000;

// tan^2 of 36 degrees (5 - 2 sqrt 5 = 0.527864045...) in millionths, rounded down: a turn away
// from the land passes the early exit's test when the square of its tangent is at most this.
const TAN2_36_MILLIONTHS: i128 = 527_864;

// A rectangle no outline point lies on: a root has no cell lines to label.
const NO_LINES: [i64; 4] = [i64::MIN, i64::MIN, i64::MAX, i64::MAX];

/// What the reach rule did, counted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ReachCounters {
    /// Closed blocks the early exit gave whole, without an overlay.
    pub(super) early_exits: u64,
    /// Closed blocks that the overlay found wholly within the reach, given whole.
    pub(super) whole: u64,
    /// Closed blocks given as their roots.
    pub(super) trimmed: u64,
    /// The roots given out, every piece of a root's hole cut counted.
    pub(super) roots: u64,
    /// Closed blocks whose roots could not be made (an outline that fails the exact test, a
    /// hole no line cuts), given whole.
    pub(super) failed: u64,
    /// Calls of the overlay: the union cut to the block, made again where built parcels join
    /// it, and the cut of each curb return beside a land edge.
    pub(super) overlays: u64,
}

/// The blocks the split is given for `block` cut by `method` (`docs/parcels.md` section 3.10):
/// the block itself, or, for a closed block under the box split whose land reaches past its
/// streets' reach, its roots, each in the block's own frame (the same `origin`), with its key,
/// edge kinds, sides and the built parcels it holds.
///
/// The block itself for the strips, for large land, for a block the early exit passes and for
/// one the overlay finds wholly within the reach. The cost is stated at `reach::roots_of`:
/// nothing for the strips and large land, `O(n)` for the early exit.
pub fn split_input(block: &RoadBlock, method: SplitMethod) -> Cow<'_, [RoadBlock]> {
    if method == SplitMethod::Strips || block.land != BlockLand::Closed {
        return Cow::Borrowed(std::slice::from_ref(block));
    }
    match roots_of(block, &mut ReachCounters::default()) {
        Some(roots) => Cow::Owned(roots),
        None => Cow::Borrowed(std::slice::from_ref(block)),
    }
}

/// Cuts `block` by the method of `profile` through [`split_input`]: the free parcels of the
/// block, or of each of its roots in their order, in the block's own frame. The block's built
/// parcels are kept out of them and the caller passes those through unchanged, as
/// [`split_block`] has it.
///
/// The cost of [`split_input`] and the split's on each block it gives.
pub fn split_road_block(block: &RoadBlock, profile: &Profile) -> Vec<Parcel> {
    let mut parcels = Vec::new();
    for given in split_blocks(block, profile.method) {
        parcels.extend(split_block(&given, profile));
    }
    parcels
}

/// The blocks of [`split_input`] in the split's normal form ([`Block::new`]), in their order:
/// what [`split_road_block`] cuts, for a caller that keeps them beside the cut (the paint's
/// cut keeps each with its box split's tree, `paint::cut_painted`). One the split's check
/// refuses is left out, as [`split_road_block`] leaves it.
///
/// The cost of [`split_input`] and `O(n + s log s)` for each block it gives.
pub fn split_blocks(block: &RoadBlock, method: SplitMethod) -> Vec<Block> {
    (split_input(block, method).iter())
        .filter_map(|input| Block::new(&input.input).ok())
        .collect()
}

/// The roots of the closed block `block`, or `None` when the block is given whole.
///
/// **Early exit**, with no overlay: a block whose bounding box is at most 100 m on one axis,
/// that has a street edge, whose every edge is a street edge or a curb return, and none of
/// whose vertices turns away from its land by more than 36 degrees, is given whole. Every point
/// of such a block lies within 50 m of its outline. Where the nearest point of the outline is
/// inside an edge, that edge's apron covers it; where it is a vertex, the vertex turns away
/// from the land (no point's nearest point is a vertex that turns towards it), and the triangle
/// of that turn covers the land within `60.5 m x cos 18 deg = 57.5 m` of it. No curb return is
/// cut (none lies beside a land edge) and no frontage stops.
///
/// Otherwise one overlay (the union of the shapes cut to the block), one more for each curb
/// return beside a land edge, and one more where built parcels lie beyond the reach:
/// `O((A + n) log (A + n))` each for the `A` shapes of the `n` outline edges, `O(m)` to label
/// the `m` edges of the result against the outline edges in their 8 m lookup cell, the rear
/// thinning, `O(r^2)` for the exact test of each root of `r` vertices and the hole cut's cost
/// ([`cut_holes`]) for a root with a hole; `O(b (m + v))` for `b` built parcels of `v`
/// vertices.
pub(super) fn roots_of(block: &RoadBlock, counters: &mut ReachCounters) -> Option<Vec<RoadBlock>> {
    let input = &block.input;
    if surely_covered(input) {
        counters.early_exits += 1;
        return None;
    }
    let outline = &input.outline;
    let n = outline.len();
    let mut shapes: Vec<Vec<Point>> = Vec::new();
    ring_shapes(input, &mut shapes, counters);
    // the outline's edges as the chain runs, with the road on the left: a root runs against them
    let mut pieces: Vec<Piece> = (0..n)
        .map(|i| Piece {
            a: outline[(i + 1) % n],
            b: outline[i],
            s: 0,
            edge: i as u32,
        })
        .collect();
    let origin = outline[0];
    counters.overlays += 1;
    let Some(mut region) = intersection(origin, std::slice::from_ref(outline), &shapes) else {
        counters.failed += 1;
        return None;
    };
    let mut parts = read_parts(&region, &pieces);
    if is_whole(&parts, n) {
        counters.whole += 1;
        return None;
    }

    // Built parcels beyond the reach join the land, widened by the seam: the parcel and the
    // seam's hull of each of its edges (the parcel's Minkowski sum with the seam's square).
    let beyond: Vec<Vec<Point>> = (input.built.iter())
        .map(|b| counter_clockwise(&b.polygon))
        .filter(|polygon| beyond_reach(polygon, outline, &region))
        .collect();
    if !beyond.is_empty() {
        for polygon in beyond {
            let v = polygon.len();
            for j in 0..v {
                let hull = seam_hull(&[polygon[j], polygon[(j + 1) % v]]);
                let h = hull.len();
                // a root runs along the hull's outer edges with the hull on its left
                pieces.extend((0..h).map(|k| Piece {
                    a: hull[(k + 1) % h],
                    b: hull[k],
                    s: 1,
                    edge: 0,
                }));
                shapes.push(hull);
            }
            shapes.push(polygon);
        }
        counters.overlays += 1;
        let Some(again) = intersection(origin, std::slice::from_ref(outline), &shapes) else {
            counters.failed += 1;
            return None;
        };
        region = again;
        parts = read_parts(&region, &pieces);
        if is_whole(&parts, n) {
            counters.whole += 1;
            return None;
        }
    }

    match make_roots(block, &parts) {
        Some(roots) => {
            counters.trimmed += 1;
            counters.roots += roots.len() as u64;
            Some(roots)
        }
        None => {
            counters.failed += 1;
            None
        }
    }
}

// Whether the early exit holds (see `roots_of`). Integers only. `O(n)`.
fn surely_covered(input: &BlockInput) -> bool {
    let p = &input.outline;
    let n = p.len();
    let b = bounds(p);
    if (b[2] - b[0] > NARROW_MM && b[3] - b[1] > NARROW_MM)
        || !input.edge_kind.contains(&EdgeKind::Street)
        || input.edge_kind.contains(&EdgeKind::Land)
    {
        return false;
    }
    (0..n).all(|i| {
        let (d1, d2) = (sub(p[i], p[(i + n - 1) % n]), sub(p[(i + 1) % n], p[i]));
        let (c, d) = (cross(d1, d2), dot(d1, d2));
        // the outline runs counter-clockwise: a turn to the right turns away from the land
        c >= 0 || (d > 0 && c * c * 1_000_000 <= TAN2_36_MILLIONTHS * d * d)
    })
}

fn has_apron(kind: EdgeKind) -> bool {
    matches!(kind, EdgeKind::Street | EdgeKind::CurbReturn)
}

// The shapes every street edge and curb return of the block's ring lays (section 3.5, step 2),
// appended to `out`. Outline edge `i` runs from `p[i]` to `p[i + 1]` with the land on its left;
// as the chain runs it is the edge from `p[i + 1]` to `p[i]`, and the chain's next edge is the
// outline's edge before it. `O(n)` shapes, besides the walks past curb returns (`O(n)` at worst
// each) and one overlay per curb return beside a land edge.
fn ring_shapes(input: &BlockInput, out: &mut Vec<Vec<Point>>, counters: &mut ReachCounters) {
    let p = &input.outline;
    let n = p.len();
    let kind = |i: usize| input.edge_kind[i];
    // The first edge from edge `i` on, along the outline (`forward`) or against it, that is no
    // curb return; `i` itself not counted.
    let past = |i: usize, forward: bool| {
        (1..n)
            .map(|step| {
                if forward {
                    (i + step) % n
                } else {
                    (i + n - step) % n
                }
            })
            .find(|&j| kind(j) != EdgeKind::CurbReturn)
    };
    for i in 0..n {
        let k = kind(i);
        if !has_apron(k) {
            continue;
        }
        let (a, b) = (p[(i + 1) % n], p[i]);
        let before = (i + n - 1) % n;
        let next = has_apron(kind(before)).then_some(p[before]);
        if k == EdgeKind::Street {
            // The frontage stops where the curb goes on in a land edge, directly or after a
            // curb return: at the chain's start `a` when the outline after the edge does, at
            // its end `b` when the outline before it does.
            let land = |j: Option<usize>| j.is_some_and(|j| kind(j) == EdgeKind::Land);
            street_shapes(a, b, next, land(past(i, true)), land(past(i, false)), out);
            continue;
        }
        let from = out.len();
        street_shapes(a, b, next, false, false, out);
        // the street edges past the return: before it as the chain runs is after it along the
        // outline
        let street = |j: Option<usize>| {
            j.filter(|&j| kind(j) == EdgeKind::Street)
                .map(|j| (p[(j + 1) % n], p[j]))
        };
        let (before, after) = (street(past(i, true)), street(past(i, false)));
        if before.is_some() != after.is_some() {
            counters.overlays += 1;
        }
        cut_return_to_streets(before, after, a, from, out);
    }
}

// The parts of the overlay's result with their rings read: each edge labelled with the outline
// edge (or the edge of a built parcel's seam) it lies on, those runs joined, the rear thinned
// by the rear sag, as large land's parts are read (section 3.5, steps 5 and 6).
fn read_parts(region: &[Shape], pieces: &[Piece]) -> Vec<Vec<PartRing>> {
    let lookup = Lookup::new([0, 0], pieces);
    region
        .iter()
        .map(|shape| {
            std::iter::once(&shape.outer)
                .chain(&shape.holes)
                .map(|ring| PartRing::read(ring, pieces, &lookup, NO_LINES))
                .collect()
        })
        .collect()
}

// The outline edge an edge of a part's ring lies on, or `None` (rear, or a built parcel's seam).
fn on_outline(along: Along, n: usize) -> Option<usize> {
    match along {
        Along::Chain(index) if (index as usize) < n => Some(index as usize),
        _ => None,
    }
}

// Whether the result is the whole block: one part without a hole, every edge on the outline.
fn is_whole(parts: &[Vec<PartRing>], n: usize) -> bool {
    match parts {
        [part] => part.len() == 1 && part[0].along.iter().all(|&a| on_outline(a, n).is_some()),
        _ => false,
    }
}

fn counter_clockwise(polygon: &[Point]) -> Vec<Point> {
    let mut polygon = polygon.to_vec();
    if twice_area(&polygon) < 0 {
        polygon.reverse();
    }
    polygon
}

// Whether a built parcel reaches past the reach: one of its vertices, or the middle of one of
// its edges, lies strictly inside the block and outside every part of `region` (or in one of a
// part's holes). Points on or outside the block's outline say nothing: a parcel made by the
// split may stand a rounding past a street edge. `O(v (n + m))`.
fn beyond_reach(polygon: &[Point], outline: &[Point], region: &[Shape]) -> bool {
    let v = polygon.len();
    let doubled = |i: usize| {
        let (a, b) = (polygon[i], polygon[(i + 1) % v]);
        [a, b]
    };
    let in_region = |place: &dyn Fn(&[Point]) -> Place| {
        region.iter().any(|shape| {
            place(&shape.outer) != Place::Outside
                && !shape.holes.iter().any(|hole| place(hole) == Place::Inside)
        })
    };
    (0..v).any(|i| {
        let at = polygon[i];
        let [a, b] = doubled(i);
        (point_in_polygon(outline, at) == Place::Inside
            && !in_region(&|ring: &[Point]| point_in_polygon(ring, at)))
            || (midpoint_in_polygon(outline, a, b) == Place::Inside
                && !in_region(&|ring: &[Point]| midpoint_in_polygon(ring, a, b)))
    })
}

// The roots of the parts that have a street edge, in their order, each cut as section 3.6 cuts
// a hole when it goes round land out of reach, written in the block's frame, with the built
// parcels each shares area with. `None` when one cannot be made.
fn make_roots(block: &RoadBlock, parts: &[Vec<PartRing>]) -> Option<Vec<RoadBlock>> {
    let input = &block.input;
    let n = input.outline.len();
    let world = |p: Point| [p[0] + block.origin[0], p[1] + block.origin[1]];
    // each with its smallest side key and its smallest vertex, the order of the roots
    let mut lands: Vec<(u64, Point, Land)> = Vec::new();
    for part in parts {
        let street = part.iter().any(|ring| {
            (ring.along.iter())
                .any(|&a| on_outline(a, n).is_some_and(|i| input.edge_kind[i] == EdgeKind::Street))
        });
        if !street {
            continue;
        }
        // the block's sides in the order the root's rings meet them: a street edge lies wholly
        // in its own apron, so each side is one run of one root
        let mut number = vec![NO_SIDE; input.sides.len()];
        let mut sides = Vec::new();
        let mut rings = Vec::with_capacity(part.len());
        for ring in part {
            let m = ring.points.len();
            let mut kinds = Vec::with_capacity(m);
            let mut edge_side = Vec::with_capacity(m);
            let mut roads = Vec::with_capacity(m);
            for &along in &ring.along {
                let (kind, side) = match on_outline(along, n) {
                    Some(i) if input.edge_kind[i] == EdgeKind::Street => {
                        (EdgeKind::Street, input.edge_side[i] as usize)
                    }
                    Some(i) => (input.edge_kind[i], usize::MAX),
                    None => (EdgeKind::Land, usize::MAX),
                };
                // a street edge of a root runs along the road of the outline edge it lies on
                let road = on_outline(along, n).and_then(|i| block.frontage.get(i).copied());
                roads.push(road.flatten());
                kinds.push(kind);
                edge_side.push(match side {
                    usize::MAX => NO_SIDE,
                    side => {
                        if number[side] == NO_SIDE {
                            number[side] = sides.len() as u32;
                            sides.push(input.sides[side]);
                        }
                        number[side]
                    }
                });
            }
            rings.push(LandRing {
                points: ring.points.iter().map(|&p| world(p)).collect(),
                kinds,
                edge_side,
                roads,
            });
        }
        let least_key = sides.iter().map(|s| s.start_key).min().unwrap_or(u64::MAX);
        let smallest = rings[0].points.iter().copied().min().unwrap_or([0, 0]);
        let land = Land {
            land: BlockLand::Closed,
            key: 0,
            rings,
            sides,
        };
        lands.push((least_key, smallest, land));
    }
    lands.sort_by_key(|&(key, smallest, _)| (key, smallest));

    let mut roots = Vec::new();
    for (k, (_, _, mut land)) in lands.into_iter().enumerate() {
        land.key = root_key(input.key, k as u32);
        if land.rings.len() == 1 {
            roots.push(finish_at(land.into_draft(), block.origin).ok()?);
            continue;
        }
        let cut = cut_holes(land);
        if !cut.uncut.is_empty() {
            return None;
        }
        for draft in cut.drafts {
            roots.push(finish_at(draft, block.origin).ok()?);
        }
    }
    if !input.built.is_empty() {
        for root in &mut roots {
            root.input.built = (input.built.iter())
                .filter(|b| polygons_overlap(&root.input.outline, &counter_clockwise(&b.polygon)))
                .cloned()
                .collect();
        }
    }
    Some(roots)
}
