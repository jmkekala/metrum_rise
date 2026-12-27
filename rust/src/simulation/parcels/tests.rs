// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the parcel foundation (`PARCEL-02`): the exact tests with their audit cases, the
//! two checks on hand-made faulty results, the stored prototype results, and the seeded sweep
//! that sets the exact tests against the separate check.

use super::check::{Violations, check_parcels, frontage_flags, frontage_length};
use super::fixtures::{
    RawBlock, TestProfile, expected, generated_key, stored_results, survey_key, test_block,
    test_blocks,
};
use super::generate::{Rng, generated_block};
use super::geom::probe::{inside_without_the_cut, overlap_without_the_cut};
use super::geom::*;
use super::hash::{block_hash, list_hash, mix};
use super::slab_check::{self, TOLERANCE_MM2};
use super::types::*;
use std::cmp::Ordering;

// ---------------------------------------------------------------------------------------------
// The exact tests, one by one (`docs/parcels.md` section 11).
// ---------------------------------------------------------------------------------------------

const SQUARE: [Point; 4] = [[0, 0], [10, 0], [10, 10], [0, 10]];

#[test]
fn point_in_polygon_follows_the_half_open_rule() {
    assert_eq!(point_in_polygon(&SQUARE, [5, 5]), Place::Inside);
    assert_eq!(point_in_polygon(&SQUARE, [10, 5]), Place::OnOutline);
    assert_eq!(point_in_polygon(&SQUARE, [10, 10]), Place::OnOutline);
    assert_eq!(point_in_polygon(&SQUARE, [11, 5]), Place::Outside);
    assert_eq!(point_in_polygon(&SQUARE, [-1, 0]), Place::Outside);
    // a clockwise polygon answers the same
    let mut cw = SQUARE;
    cw.reverse();
    assert_eq!(point_in_polygon(&cw, [5, 5]), Place::Inside);
    assert_eq!(point_in_polygon(&cw, [5, 11]), Place::Outside);
    // The horizontal line through the query passes through vertices. A diamond's left and
    // right corners are at the query's height: each belongs to exactly one of its two edges,
    // so the count is one crossing on each side, not none or two.
    let diamond = [[0, -5], [5, 0], [0, 5], [-5, 0]];
    assert_eq!(point_in_polygon(&diamond, [0, 0]), Place::Inside);
    assert_eq!(point_in_polygon(&diamond, [-9, 0]), Place::Outside);
    assert_eq!(point_in_polygon(&diamond, [9, 0]), Place::Outside);
    // A notch whose tip is at the query's height: the line touches the tip and stays outside.
    let notched = [[0, 0], [10, 0], [10, 10], [5, 4], [0, 10]];
    assert_eq!(point_in_polygon(&notched, [5, 5]), Place::Outside);
    assert_eq!(point_in_polygon(&notched, [2, 4]), Place::Inside);
    assert_eq!(point_in_polygon(&notched, [8, 4]), Place::Inside);
    assert_eq!(point_in_polygon(&notched, [5, 4]), Place::OnOutline);
    assert_eq!(point_in_polygon(&notched, [5, 3]), Place::Inside);
}

#[test]
fn midpoints_are_tested_in_doubled_coordinates() {
    // the middle of (0,0) (1,1) is (0.5, 0.5): inside the unit square, on no lattice point
    let unit = [[0, 0], [1, 0], [1, 1], [0, 1]];
    assert_eq!(midpoint_in_polygon(&unit, [0, 0], [1, 1]), Place::Inside);
    assert_eq!(midpoint_in_polygon(&unit, [0, 0], [1, 0]), Place::OnOutline);
    assert_eq!(midpoint_in_polygon(&unit, [1, 0], [2, 1]), Place::Outside);
    // the middle of a diagonal of a triangle lies on its slanted edge
    let triangle = [[0, 0], [3, 0], [0, 3]];
    assert_eq!(
        midpoint_in_polygon(&triangle, [3, 0], [0, 3]),
        Place::OnOutline
    );
    assert_eq!(
        midpoint_in_polygon(&triangle, [0, 0], [1, 0]),
        Place::OnOutline
    );
    assert_eq!(
        midpoint_in_polygon(&triangle, [0, 0], [1, 1]),
        Place::Inside
    );
}

#[test]
fn segments_cross_properly_only_when_both_are_cut_inside() {
    // an X
    assert!(cross_properly([0, 0], [4, 4], [0, 4], [4, 0]));
    // a T: one end on the other segment
    assert!(!cross_properly([0, 0], [4, 0], [2, 0], [2, 3]));
    // a shared end, a collinear overlap, apart
    assert!(!cross_properly([0, 0], [4, 0], [4, 0], [6, 3]));
    assert!(!cross_properly([0, 0], [4, 0], [2, 0], [6, 0]));
    assert!(!cross_properly([0, 0], [4, 0], [0, 1], [4, 1]));
    // the lines cross, the segments do not reach
    assert!(!cross_properly([0, 0], [1, 1], [0, 4], [4, 0]));
}

#[test]
fn segments_touch_when_they_share_any_point() {
    assert!(segments_touch([0, 0], [4, 4], [0, 4], [4, 0]));
    assert!(segments_touch([0, 0], [4, 0], [2, 0], [2, 3]));
    assert!(segments_touch([0, 0], [4, 0], [4, 0], [6, 3]));
    assert!(segments_touch([0, 0], [4, 0], [2, 0], [6, 0]));
    // one inside the other on one line
    assert!(segments_touch([0, 0], [9, 0], [2, 0], [6, 0]));
    // collinear and apart, parallel, lines cross beyond the ends
    assert!(!segments_touch([0, 0], [4, 0], [5, 0], [6, 0]));
    assert!(!segments_touch([0, 0], [4, 0], [0, 1], [4, 1]));
    assert!(!segments_touch([0, 0], [1, 1], [0, 4], [4, 0]));
}

// `segments_touch` without its early answer, kept here as it was: all four orientations first,
// then the proper crossing and the four ends.
fn segments_touch_without_the_early_answer(a: Point, b: Point, c: Point, d: Point) -> bool {
    let o1 = sgn(orient(a, b, c));
    let o2 = sgn(orient(a, b, d));
    let o3 = sgn(orient(c, d, a));
    let o4 = sgn(orient(c, d, b));
    if o1 * o2 < 0 && o3 * o4 < 0 {
        return true;
    }
    (o1 == 0 && on_segment(a, b, c))
        || (o2 == 0 && on_segment(a, b, d))
        || (o3 == 0 && on_segment(c, d, a))
        || (o4 == 0 && on_segment(c, d, b))
}

// What the cases of the early answer's test reached.
#[derive(Default, Debug)]
struct TouchCounts {
    calls: u32,
    early: u32,
    touching: u32,
    on_one_line: u32,
    zero_length: u32,
}

// Sets `segments_touch` against the copy without the early answer, for the eight ways to write
// the same two segments (either end first, either segment first): the early answer reads only
// the second segment's ends against the first one's line, so the order matters to it.
fn compare_touch(q: [Point; 4], counts: &mut TouchCounts) {
    let [a, b, c, d] = q;
    let orders = [
        [a, b, c, d],
        [b, a, c, d],
        [a, b, d, c],
        [b, a, d, c],
        [c, d, a, b],
        [d, c, a, b],
        [c, d, b, a],
        [d, c, b, a],
    ];
    for [a, b, c, d] in orders {
        let with = segments_touch(a, b, c, d);
        let without = segments_touch_without_the_early_answer(a, b, c, d);
        assert_eq!(with, without, "{a:?} {b:?} {c:?} {d:?}");
        let (o1, o2) = (sgn(orient(a, b, c)), sgn(orient(a, b, d)));
        counts.calls += 1;
        counts.early += (o1 * o2 > 0) as u32;
        counts.touching += with as u32;
        counts.on_one_line += (a != b && c != d && o1 == 0 && o2 == 0) as u32;
        counts.zero_length += (a == b || c == d) as u32;
    }
}

// One generated quadruple `a b c d` for the early answer's test. The first segment is drawn on
// a lattice of `g + 1` values each way; the second is aimed by `maker`: 0 free, 1 on the first
// one's line, 2 from a point of the first (an end or a lattice point between), 3 of zero
// length, 4 the first of zero length, 5 a hair beside the first one's line. Half the cases
// are then moved far from the origin.
fn touch_case(r: &mut Rng) -> [Point; 4] {
    // a small lattice makes shared and collinear points common by chance; the wide one is a
    // sixth of a block's extent, so that the points along the line (from two steps before the
    // segment to two beyond it) span a whole block and no more
    let g: u64 = if r.below(2) == 0 {
        6
    } else {
        (MAX_BLOCK_EXTENT_MM / 6) as u64
    };
    let point = |r: &mut Rng| [r.below(g + 1) as i64, r.below(g + 1) as i64];
    let (a, mut b) = (point(r), point(r));
    let step = sub(b, a);
    let along = |r: &mut Rng| {
        // `a + t (b - a)` for a whole `t` from -2 to 3: before, on and beyond the segment
        let t = r.below(6) as i64 - 2;
        [a[0] + t * step[0], a[1] + t * step[1]]
    };
    let between = |r: &mut Rng| {
        // a lattice point of the closed segment: `a + k (b - a) / gcd`
        let n = gcd(step[0], step[1]).max(1);
        let k = r.below(n as u64 + 1) as i64;
        [a[0] + step[0] / n * k, a[1] + step[1] / n * k]
    };
    let (c, d) = match r.below(6) {
        0 => (point(r), point(r)),
        1 => (along(r), along(r)),
        2 => (between(r), point(r)),
        3 => {
            let c = if r.below(2) == 0 {
                between(r)
            } else {
                point(r)
            };
            (c, c)
        }
        4 => {
            b = a;
            let c = if r.below(2) == 0 { a } else { point(r) };
            (c, point(r))
        }
        _ => {
            // one millimetre off two points of the line, on the same side or on both
            let (p, q) = (along(r), along(r));
            let side = r.below(2) as i64 * 2 - 1;
            let other = if r.below(2) == 0 { side } else { -side };
            ([p[0], p[1] + side], [q[0], q[1] + other])
        }
    };
    let far = match r.below(4) {
        0 => [1_000_000_000, -1_000_000_000],
        1 => [-(1i64 << 40), 1i64 << 40],
        _ => [0, 0],
    };
    [a, b, c, d].map(|p| [p[0] + far[0], p[1] + far[1]])
}

#[test]
fn the_early_answer_of_segments_touch_changes_no_result() {
    // every quadruple of a lattice of four values each way: each way two short segments can
    // lie (crossing, touching at an end or inside, on one line apart or over each other, of
    // zero length) is among them
    let mut small = TouchCounts::default();
    let at = |i: u32| [(i % 4) as i64, (i / 4 % 4) as i64];
    for i in 0..1u32 << 16 {
        // one order is enough: the other seven are other values of `i`
        let (a, b, c, d) = (at(i), at(i >> 4), at(i >> 8), at(i >> 12));
        let with = segments_touch(a, b, c, d);
        assert_eq!(
            with,
            segments_touch_without_the_early_answer(a, b, c, d),
            "{a:?} {b:?} {c:?} {d:?}"
        );
        small.calls += 1;
        small.early += (sgn(orient(a, b, c)) * sgn(orient(a, b, d)) > 0) as u32;
        small.touching += with as u32;
    }
    assert!(small.early > 10_000 && small.touching > 10_000, "{small:?}");

    let mut counts = TouchCounts::default();
    for case in 0..20_000 {
        compare_touch(touch_case(&mut Rng::for_case(61, case)), &mut counts);
    }
    // the cases reach what they are aimed at
    assert_eq!(counts.calls, 160_000);
    assert!(
        counts.early > 20_000
            && counts.touching > 20_000
            && counts.on_one_line > 10_000
            && counts.zero_length > 20_000,
        "{counts:?}"
    );
}

#[test]
fn a_simple_polygon_has_no_touching_edges_no_fold_and_no_empty_edge() {
    assert!(is_simple(&SQUARE));
    let mut cw = SQUARE;
    cw.reverse();
    assert!(is_simple(&cw));
    assert!(is_simple(&[[0, 0], [3, 0], [0, 3]]));
    // collinear vertices on an edge are allowed
    assert!(is_simple(&[[0, 0], [5, 0], [10, 0], [10, 10], [0, 10]]));
    // fewer than three vertices
    assert!(!is_simple(&[[0, 0], [3, 0]]));
    // two edges cross (a bow tie)
    assert!(!is_simple(&[[0, 0], [10, 10], [10, 0], [0, 10]]));
    // an edge of zero length
    assert!(!is_simple(&[[0, 0], [10, 0], [10, 0], [10, 10]]));
    // a spike: an edge folds back onto the one before it
    assert!(!is_simple(&[[0, 0], [10, 0], [5, 0], [5, 10]]));
    // the fold at the closing vertex (last edge back onto the first)
    assert!(!is_simple(&[[0, 0], [10, 0], [10, 10], [5, 0]]));
    // two edges that are not neighbours touch at a vertex (a pinched figure)
    assert!(!is_simple(&[
        [0, 0],
        [4, 0],
        [2, 2],
        [4, 4],
        [0, 4],
        [2, 2]
    ]));
    // a vertex lies on an edge that is not its neighbour
    assert!(!is_simple(&[[0, 0], [10, 0], [10, 10], [5, 0], [0, 10]]));
}

#[test]
fn inside_the_land_allows_touching_and_refuses_any_part_outside() {
    let land = [[0, 0], [100, 0], [100, 100], [0, 100]];
    assert!(inside_land(&land, &land));
    assert!(inside_land(&land, &[[0, 0], [50, 0], [50, 50], [0, 50]]));
    assert!(inside_land(&land, &[[10, 10], [20, 10], [20, 20]]));
    // a vertex outside
    assert!(!inside_land(&land, &[[50, 50], [101, 50], [60, 60]]));
    // every vertex inside or on the outline, an edge crosses a notch of the land
    let notched = [[0, 0], [100, 0], [100, 100], [50, 40], [0, 100]];
    assert!(!inside_land(
        &notched,
        &[[10, 10], [90, 10], [90, 60], [10, 60]]
    ));
    // every vertex on the outline and nothing crossing properly: the edge from (0,100) to
    // (100,100) runs over the notch; its middle is outside
    assert!(!inside_land(
        &notched,
        &[[0, 0], [100, 0], [100, 100], [0, 100]]
    ));
    assert!(inside_land(&notched, &[[0, 0], [100, 0], [50, 40]]));
}

#[test]
fn inward_rounding_takes_the_nearest_corner_on_the_land_side() {
    // the reference edge runs along +x: left of it is y >= 0
    let (a, b) = ([0, 0], [10, 0]);
    // a lattice point stays
    assert_eq!(round_inward([3, 0], 1, a, b), [3, 0]);
    // (3.4, 0.4) -> (3, 0); (3.6, 0.6) -> (4, 1)
    assert_eq!(round_inward([34, 4], 10, a, b), [3, 0]);
    assert_eq!(round_inward([36, 6], 10, a, b), [4, 1]);
    // a point just right of the line (y = -0.2): the cell's lower corners are right of the
    // line, so the nearest corner on or left of it is taken
    assert_eq!(round_inward([34, -2], 10, a, b), [3, 0]);
    // the middle of a cell is as near to all four corners: the smaller point wins
    assert_eq!(round_inward([5, 5], 10, a, b), [0, 0]);
    assert_eq!(round_inward([35, 15], 10, a, b), [3, 1]);
    // against a slanted edge (the line y = x, left is above): the corner (1, 0) of the cell of
    // (0.6, 0.4) is right of the line and is passed over though it is the nearest
    assert_eq!(round_inward([6, 4], 10, [0, 0], [5, 5]), [0, 0]);
    assert_eq!(round_inward([7, 6], 10, [0, 0], [5, 5]), [1, 1]);
    // more than a cell right of the line: no corner is on the land side, the lower left
    // corner is returned
    assert_eq!(round_inward([5, -25], 10, a, b), [0, -3]);
}

#[test]
fn the_integer_square_root_is_exact_at_every_size() {
    for v in 0u128..2_000 {
        let r = isqrt(v);
        assert!(r * r <= v && (r + 1) * (r + 1) > v, "{v}");
    }
    // round squares and their neighbours, up to the sizes of the module (2^88) and beyond the
    // exactness of the floating-point guess (2^53)
    for bits in [20u32, 26, 27, 31, 40, 44, 52, 53, 54, 60, 63] {
        for d in [0u128, 1, 2, 12_345] {
            let r = (1u128 << bits) + d;
            assert_eq!(isqrt(r * r), r);
            assert_eq!(isqrt(r * r - 1), r - 1);
            assert_eq!(isqrt(r * r + 2 * r), r);
            assert_eq!(isqrt(r * r + 2 * r + 1), r + 1);
        }
    }
    // rounding to the nearest: 2 -> 1.41 -> 1, 3 -> 1.73 -> 2, 6 -> 2.45 -> 2, 7 -> 2.65 -> 3
    assert_eq!([2, 3, 6, 7, 12, 13].map(round_len), [1, 2, 2, 3, 3, 4]);
    assert_eq!(round_len(len2([3_000, 4_000])), 5_000);
    assert_eq!(round_len(len2([2_000_000, 2_000_000])), 2_828_427);
}

#[test]
fn wide_products_compare_exactly() {
    // against plain 128-bit products where those fit
    let values = [-7i128, -1, 0, 1, 3, 1 << 40, -(1 << 40), (1 << 62) + 5];
    for a in values {
        for b in values {
            for c in values {
                for d in values {
                    assert_eq!(
                        cmp_products(a, b, c, d),
                        (a * b).cmp(&(c * d)),
                        "{a} {b} {c} {d}"
                    );
                }
            }
        }
    }
    // beyond 128 bits: (2^100 + 1)(2^100 - 1) = 2^200 - 1 < 2^200
    let big = 1i128 << 100;
    assert_eq!(cmp_products(big + 1, big - 1, big, big), Ordering::Less);
    assert_eq!(cmp_products(big, big, big + 1, big - 1), Ordering::Greater);
    assert_eq!(cmp_products(-big, big, big + 1, 1 - big), Ordering::Less);
    assert_eq!(cmp_products(big + 1, 1 - big, -big, big), Ordering::Greater);
    assert_eq!(
        cmp_products(big + 3, big - 3, big - 3, big + 3),
        Ordering::Equal
    );
    assert_eq!(mul_wide(u128::MAX, u128::MAX), (u128::MAX - 1, 1));
    assert_eq!(mul_wide(1 << 127, 4), (2, 0));
}

#[test]
fn polygons_overlap_only_when_they_share_area() {
    let right = [[10, 0], [20, 0], [20, 10], [10, 10]];
    let corner = [[10, 10], [20, 10], [20, 20], [10, 20]];
    let inner = [[2, 2], [8, 2], [8, 8], [2, 8]];
    let shifted = [[5, 5], [15, 5], [15, 15], [5, 15]];
    // sharing an edge or a corner is no overlap
    assert!(!polygons_overlap(&SQUARE, &right));
    assert!(!polygons_overlap(&SQUARE, &corner));
    assert!(!polygons_overlap(&SQUARE, &[[30, 30], [40, 30], [40, 40]]));
    // edges cross; one inside the other; the same polygon twice
    assert!(polygons_overlap(&SQUARE, &shifted));
    assert!(polygons_overlap(&SQUARE, &inner) && polygons_overlap(&inner, &SQUARE));
    assert!(polygons_overlap(&SQUARE, &SQUARE));
    // Two edges run along each other the same way and nothing else shows it: a square and a
    // square of half its height on the same base. No edges cross properly; no vertex of
    // either is strictly inside the other.
    let low = [[0, 0], [10, 0], [10, 5], [0, 5]];
    assert!(polygons_overlap(&SQUARE, &low) && polygons_overlap(&low, &SQUARE));
    // Edges along each other in opposite directions: neighbours across a shared stretch.
    let above = [[3, 10], [7, 10], [7, 20], [3, 20]];
    assert!(!polygons_overlap(&SQUARE, &above));
    // bounding boxes share area, the polygons do not: two triangles across a diagonal gap
    assert!(!polygons_overlap(
        &[[0, 0], [10, 0], [0, 10]],
        &[[11, 0], [11, 11], [0, 11]]
    ));
}

#[test]
fn the_tests_hold_their_number_sizes_at_the_full_block_extent() {
    // Test builds trap integer overflow, so running the tests on shapes that span the whole
    // 2 km, far from the origin, shows that no product leaves its stated size.
    let far = 1_000_000_000i64;
    let k = MAX_BLOCK_EXTENT_MM / 50_000;
    let stretch = |p: &[Point]| -> Vec<Point> {
        p.iter()
            .map(|q| [far + (q[0] + 20_000) * k, far + (q[1] + 20_000) * k])
            .collect()
    };
    let (a, b) = (stretch(&PINWHEEL_A), stretch(&PINWHEEL_B));
    let land = stretch(&[
        [-20_000, -20_000],
        [30_000, -20_000],
        [30_000, 30_000],
        [-20_000, 30_000],
    ]);
    assert_eq!(land[2][0] - land[0][0], MAX_BLOCK_EXTENT_MM);
    assert!(is_simple(&a) && is_simple(&b) && twice_area(&a) > 0);
    assert!(polygons_overlap(&a, &b) && !overlap_without_the_cut(&a, &b));
    assert!(inside_land(&land, &a) && inside_land(&land, &b) && inside_land(&land, &land));
    assert!(!inside_land(&a, &land) && !inside_land(&a, &b));
    assert_eq!(point_in_polygon(&land, a[0]), Place::Inside);
    assert_eq!(midpoint_in_polygon(&land, land[0], land[2]), Place::Inside);
    assert_eq!(round_len(len2(sub(land[2], land[0]))), 2_828_427);
    // the longest edge a block can have, rounded inward at an awkward fraction
    let (u, w) = (land[0], land[2]);
    let d = sub(w, u);
    let den = len2(d);
    let t = den / 3 + 1;
    let q = round_inward(
        [
            u[0] as i128 * den + d[0] as i128 * t,
            u[1] as i128 * den + d[1] as i128 * t,
        ],
        den,
        u,
        w,
    );
    assert!(orient(u, w, q) >= 0 && (q[0] - u[0] - 666_667).abs() <= 1);
    let block = Block::new(&BlockInput {
        corners: Vec::new(),
        key: 3,
        outline: land.clone(),
        edge_kind: vec![EdgeKind::Street; 4],
        edge_side: vec![0; 4],
        sides: vec![StreetSide {
            start_key: 1,
            end_key: 1,
            dead_end: false,
            rim: None,
        }],
        built: vec![],
    })
    .expect("2 km is allowed");
    let parcels = [box_parcel(a), box_parcel(b)];
    let v = check_parcels(&block, &Profile::CITY, &parcels);
    assert_eq!((v.overlap, v.outside, v.bad_polygon), (1, 0, 0));
}

// ---------------------------------------------------------------------------------------------
// The two historical faults (`docs/parcels.md` section 11): each is pinned by a case on which
// the test without its cut at vertices gives the wrong answer. Removing the cut from
// `inside_land` or `polygons_overlap` fails these tests.
// ---------------------------------------------------------------------------------------------

/// The pinwheel pair: two simple polygons that share a 10 m square. Every edge of one runs
/// through a corner of the other and on past it, so no edges cross properly, and no vertex and
/// no whole-edge middle of one lies strictly inside the other.
const PINWHEEL_A: [Point; 4] = [[10_000, 0], [10_000, 30_000], [0, 10_000], [0, -20_000]];
const PINWHEEL_B: [Point; 4] = [[0, 0], [30_000, 0], [10_000, 10_000], [-20_000, 10_000]];

/// The generated block on which an edge left the land between two outline vertices, and the
/// parcel that did it. The parcel's edge from (199045, 200753) to (161098, 188104) passes
/// through the outline's vertices 1 and 3; vertex 2 lies a third of a millimetre inside that
/// line, so between 1 and 3 the edge is outside the land.
const EDGE_LEAVES_OUTLINE: [Point; 9] = [
    [199_045, 200_753],
    [199_033, 200_749],
    [199_010, 200_741],
    [198_994, 200_736],
    [154_781, 186_338],
    [171_778, 122_452],
    [219_217, 138_421],
    [213_633, 155_683],
    [200_160, 197_308],
];
const EDGE_LEAVES_PARCEL: [Point; 5] = [
    [206_230, 178_552],
    [200_160, 197_308],
    [199_045, 200_753],
    [161_098, 188_104],
    [168_173, 166_234],
];

#[test]
fn the_pinwheel_pair_overlaps_and_only_the_cut_at_vertices_sees_it() {
    for (a, b) in [(PINWHEEL_A, PINWHEEL_B), (PINWHEEL_B, PINWHEEL_A)] {
        assert!(is_simple(&a) && twice_area(&a) > 0);
        assert!(
            polygons_overlap(&a, &b),
            "the pinwheel pair shares a 10 m square"
        );
        assert!(
            !overlap_without_the_cut(&a, &b),
            "the fault is no longer reproduced"
        );
    }
    // the smallest generated case of the research
    let (a, b) = (
        [[1, 0], [-2, 3], [-1, 1], [2, -2]],
        [[0, 0], [2, 0], [0, 1], [-3, 1]],
    );
    assert!(polygons_overlap(&a, &b) && polygons_overlap(&b, &a));
    assert!(!overlap_without_the_cut(&a, &b));
    // the separate check measures the shared square
    let shared = slab_check::shared_area(&PINWHEEL_A, &PINWHEEL_B);
    assert!((shared - 100_000_000.0).abs() < 1e-3, "{shared}");
}

#[test]
fn an_edge_that_leaves_the_land_between_two_vertices_is_seen_only_by_the_cut() {
    let land = EDGE_LEAVES_OUTLINE;
    assert!(twice_area(&land) > 0);
    assert!(is_simple(&land) && is_simple(&EDGE_LEAVES_PARCEL));
    assert!(
        !inside_land(&land, &EDGE_LEAVES_PARCEL),
        "the edge leaves the land"
    );
    assert!(
        inside_without_the_cut(&land, &EDGE_LEAVES_PARCEL),
        "the fault is not reproduced"
    );
    // the separate check measures what is outside: a sliver of a few square millimetres
    let out = slab_check::area_outside(&land, &EDGE_LEAVES_PARCEL);
    assert!(out > TOLERANCE_MM2 && out < 20.0, "{out}");
    // the smallest generated case of the research
    let land = [[7, 0], [6, 2], [7, 2], [7, 6], [0, 5]];
    assert!(is_simple(&land) && twice_area(&land) > 0);
    let triangle = [[7, 0], [7, 6], [0, 5]];
    assert!(!inside_land(&land, &triangle));
    assert!(inside_without_the_cut(&land, &triangle));
    // the same block as a test block: its other parcel was and is inside
    let stored = test_block("outside_13_26120");
    assert_eq!(stored.raw.outline, EDGE_LEAVES_OUTLINE);
}

// ---------------------------------------------------------------------------------------------
// Hand-made faulty results, one per fault class: each is caught by the kernel's checker, and
// the area faults also by the separate check.
// ---------------------------------------------------------------------------------------------

// A 100 x 60 m block with a street along its bottom edge (side 0) and land edges elsewhere.
fn street_block() -> Block {
    Block::new(&BlockInput {
        corners: Vec::new(),
        key: 1,
        outline: vec![[0, 0], [100_000, 0], [100_000, 60_000], [0, 60_000]],
        edge_kind: vec![
            EdgeKind::Street,
            EdgeKind::Land,
            EdgeKind::Land,
            EdgeKind::Land,
        ],
        edge_side: vec![0, NO_SIDE, NO_SIDE, NO_SIDE],
        sides: vec![StreetSide {
            start_key: 5,
            end_key: 6,
            dead_end: false,
            rim: None,
        }],
        built: vec![],
    })
    .expect("a valid block")
}

// A strips parcel on the street of `street_block`, from `x0` to `x1`, 30 m deep.
fn strip(x0: i64, x1: i64) -> Parcel {
    Parcel {
        polygon: vec![[x0, 0], [x1, 0], [x1, 30_000], [x0, 30_000]],
        kind: ParcelKind::Strip,
        anchor: [0, 0],
        front_start: x0,
        front_end: x1,
        pieces: 1,
    }
}

fn box_parcel(polygon: Vec<Point>) -> Parcel {
    let anchor = polygon[0];
    Parcel {
        polygon,
        kind: ParcelKind::Box,
        anchor,
        front_start: 0,
        front_end: 0,
        pieces: 1,
    }
}

fn slab_report(block: &Block, parcels: &[Parcel]) -> slab_check::SlabReport {
    slab_check::check_block(block.outline(), parcels.iter().map(|p| &p.polygon[..]))
}

#[test]
fn a_valid_result_passes_both_checks() {
    let block = street_block();
    let parcels = [
        strip(0, 20_000),
        strip(20_000, 45_000),
        strip(45_000, 100_000),
    ];
    let v = check_parcels(&block, &Profile::HOUSES, &parcels);
    assert_eq!(v, Violations::default());
    assert_eq!(v.total(), 0);
    assert!(slab_report(&block, &parcels).is_clean());
}

#[test]
fn overlapping_parcels_are_caught_by_both_checks() {
    let block = street_block();
    // each strip at least the houses' W wide, so that the overlap is the only fault
    let parcels = [
        strip(0, 20_000),
        strip(19_000, 40_000),
        strip(40_000, 60_000),
    ];
    let v = check_parcels(&block, &Profile::HOUSES, &parcels);
    assert_eq!((v.overlap, v.total()), (1, 1));
    assert_eq!(v.first_overlap, Some((0, 1)));
    let s = slab_report(&block, &parcels);
    assert_eq!((s.overlapping_pairs, s.outside, s.invalid), (1, 0, 0));
    assert!((s.largest_overlap - 30_000_000.0).abs() < 1e-3);
}

#[test]
fn the_pinwheel_overlap_is_caught_by_both_checks() {
    // land wide enough to hold the pair, a street along its bottom
    let block = Block::new(&BlockInput {
        corners: Vec::new(),
        key: 1,
        outline: vec![
            [-30_000, -30_000],
            [40_000, -30_000],
            [40_000, 40_000],
            [-30_000, 40_000],
        ],
        edge_kind: vec![
            EdgeKind::Street,
            EdgeKind::Land,
            EdgeKind::Land,
            EdgeKind::Land,
        ],
        edge_side: vec![0, NO_SIDE, NO_SIDE, NO_SIDE],
        sides: vec![StreetSide {
            start_key: 5,
            end_key: 6,
            dead_end: false,
            rim: None,
        }],
        built: vec![],
    })
    .expect("a valid block");
    let parcels = [
        box_parcel(PINWHEEL_A.to_vec()),
        box_parcel(PINWHEEL_B.to_vec()),
    ];
    let v = check_parcels(&block, &Profile::CITY, &parcels);
    assert_eq!((v.overlap, v.outside, v.bad_polygon), (1, 0, 0));
    let s = slab_report(&block, &parcels);
    assert_eq!((s.overlapping_pairs, s.outside, s.invalid), (1, 0, 0));
}

#[test]
fn a_parcel_outside_the_land_is_caught_by_both_checks() {
    let block = street_block();
    let mut far = strip(80_000, 100_500);
    far.front_end = 100_000;
    let v = check_parcels(&block, &Profile::HOUSES, &[strip(0, 20_000), far.clone()]);
    // its curb runs past the street edge's end, so by geometry it is no frontage, and the
    // building rectangle has no street to stand on
    assert_eq!((v.outside, v.rectangle, v.total()), (1, 1, 2));
    let s = slab_report(&block, &[strip(0, 20_000), far]);
    assert_eq!((s.overlapping_pairs, s.outside, s.invalid), (0, 1, 0));
    assert!((s.largest_outside - 15_000_000.0).abs() < 1e-3);
}

#[test]
fn the_edge_that_leaves_between_two_vertices_is_caught_by_both_checks() {
    let block = test_block("outside_13_26120")
        .block()
        .expect("a valid block");
    // the two parcels of the research's unfixed kernel; the second is the faulty one
    let good = Parcel {
        polygon: vec![
            [213_633, 155_683],
            [206_230, 178_552],
            [168_174, 166_234],
            [175_576, 143_365],
        ],
        kind: ParcelKind::Strip,
        anchor: [213_633, 155_683],
        front_start: 0,
        front_end: 24_037,
        pieces: 1,
    };
    let bad = Parcel {
        polygon: EDGE_LEAVES_PARCEL.to_vec(),
        kind: ParcelKind::Strip,
        anchor: [213_633, 155_683],
        front_start: 24_037,
        front_end: 47_372,
        pieces: 1,
    };
    let v = check_parcels(&block, &Profile::HOUSES, &[good.clone(), bad.clone()]);
    assert_eq!(
        (v.outside, v.overlap, v.bad_polygon, v.frontage),
        (1, 0, 0, 0)
    );
    let s = slab_report(&block, &[good, bad]);
    assert_eq!((s.overlapping_pairs, s.outside, s.invalid), (0, 1, 0));
}

#[test]
fn a_polygon_that_is_not_simple_is_caught() {
    let block = street_block();
    // a bow tie: its two slanted edges cross
    let mut bow_tie = strip(0, 20_000);
    bow_tie.polygon = vec![[0, 0], [20_000, 0], [0, 30_000], [20_000, 30_000]];
    let v = check_parcels(&block, &Profile::HOUSES, &[bow_tie.clone()]);
    // (a polygon of no signed area holds no building rectangle either)
    assert_eq!((v.bad_polygon, v.rectangle, v.total()), (1, 1, 2));
    // the separate check sees a crossing by the area it covers
    assert_eq!(slab_report(&block, &[bow_tie]).invalid, 1);
    // a clockwise polygon
    let mut clockwise = strip(30_000, 50_000);
    clockwise.polygon.reverse();
    let v = check_parcels(&block, &Profile::HOUSES, &[clockwise.clone()]);
    assert_eq!((v.bad_polygon, v.rectangle, v.total()), (1, 1, 2));
    assert_eq!(slab_report(&block, &[clockwise]).invalid, 1);
    // a spike of no area: exact only, there is nothing for an area check to measure
    let mut spike = strip(60_000, 80_000);
    spike.polygon = vec![
        [60_000, 0],
        [80_000, 0],
        [80_000, 30_000],
        [80_000, 45_000],
        [80_000, 30_000],
        [60_000, 30_000],
    ];
    let v = check_parcels(&block, &Profile::HOUSES, &[spike]);
    assert_eq!((v.bad_polygon, v.total()), (1, 1));
    // two vertices only
    let mut line = strip(0, 20_000);
    line.polygon.truncate(2);
    assert_eq!(
        check_parcels(&block, &Profile::HOUSES, &[line]).bad_polygon,
        1
    );
}

#[test]
fn an_overlap_with_a_built_parcel_is_caught_by_both_checks() {
    let block = street_block();
    let built = Parcel::built(&BuiltParcel {
        polygon: vec![[40_000, 0], [60_000, 0], [60_000, 30_000], [40_000, 30_000]],
    });
    let parcels = [strip(0, 20_000), strip(20_000, 41_000), built.clone()];
    let v = check_parcels(&block, &Profile::HOUSES, &parcels);
    assert_eq!(
        (v.built_overlap, v.overlap, v.built_pairs, v.total()),
        (1, 0, 0, 1)
    );
    assert_eq!(v.first_overlap, Some((1, 2)));
    assert_eq!(slab_report(&block, &parcels).overlapping_pairs, 1);
    // a built parcel is not asked for frontage, and beside free parcels it is no fault
    let apart = [strip(0, 20_000), strip(20_000, 40_000), built.clone()];
    assert_eq!(check_parcels(&block, &Profile::HOUSES, &apart).total(), 0);
    // two built parcels on each other are a fault of the input: counted apart
    let v = check_parcels(&block, &Profile::HOUSES, &[built.clone(), built]);
    assert_eq!((v.built_pairs, v.built_overlap, v.total()), (1, 0, 0));
}

#[test]
fn a_parcel_without_frontage_is_caught() {
    let block = street_block();
    let houses = Profile::HOUSES;
    let w = houses.rect_width;
    // a strips parcel states its frontage: 1 mm under the rectangle's width is too little
    let v = check_parcels(&block, &houses, &[strip(0, w - 1), strip(w - 1, 2 * w)]);
    // (and a parcel 1 mm narrower than the rectangle holds none)
    assert_eq!((v.frontage, v.rectangle, v.total()), (1, 1, 2));
    // at a dead end the drive width is enough, and less than it is not; the rectangle may
    // stand anywhere, here in the room behind a 5 m drive
    let mut dead = strip(50_000, 55_000);
    dead.kind = ParcelKind::DeadEnd;
    dead.polygon = vec![
        [50_000, 0],
        [55_000, 0],
        [55_000, 10_000],
        [75_000, 10_000],
        [75_000, 40_000],
        [50_000, 40_000],
    ];
    assert_eq!(check_parcels(&block, &houses, &[dead.clone()]).total(), 0);
    dead.front_end -= 1;
    assert_eq!(check_parcels(&block, &houses, &[dead]).frontage, 1);
    // a box-split parcel is measured by geometry: one in the middle of the block has none
    let island = box_parcel(vec![
        [30_000, 20_000],
        [70_000, 20_000],
        [70_000, 50_000],
        [30_000, 50_000],
    ]);
    let v = check_parcels(&block, &Profile::CITY, &[island]);
    // (without frontage the rectangle has no street to stand on)
    assert_eq!((v.frontage, v.rectangle, v.total()), (1, 1, 2));
    // one on the land edge (no street there) has none either
    let rear = box_parcel(vec![
        [30_000, 30_000],
        [70_000, 30_000],
        [70_000, 60_000],
        [30_000, 60_000],
    ]);
    assert_eq!(check_parcels(&block, &Profile::CITY, &[rear]).frontage, 1);
    // one on the street has its width: 24.71 m needed, 24.709 m is too little
    let on = |x1: i64| box_parcel(vec![[0, 0], [x1, 0], [x1, 30_000], [0, 30_000]]);
    assert_eq!(
        check_parcels(&block, &Profile::CITY, &[on(24_710)]).total(),
        0
    );
    assert_eq!(
        check_parcels(&block, &Profile::CITY, &[on(24_709)]).frontage,
        1
    );
}

#[test]
fn frontage_by_geometry_reads_position_extent_and_direction() {
    let block = street_block();
    let mut flags = Vec::new();
    // on the street: the bottom edge is frontage, the others are not
    let on = [[10_000, 0], [30_000, 0], [30_000, 20_000], [10_000, 20_000]];
    frontage_flags(&block, &on, &mut flags);
    assert_eq!(flags, [true, false, false, false]);
    assert_eq!(frontage_length(&on, &flags), 20_000);
    // one millimetre inside the street line still counts (lattice rounding of a slanted
    // curb), two do not
    let near = [[10_000, 1], [30_000, 1], [30_000, 20_000], [10_000, 20_000]];
    frontage_flags(&block, &near, &mut flags);
    assert_eq!(flags, [true, false, false, false]);
    let off = [[10_000, 2], [30_000, 2], [30_000, 20_000], [10_000, 20_000]];
    frontage_flags(&block, &off, &mut flags);
    assert_eq!(flags, [false; 4]);
    // an edge running against the street's direction is no frontage (a clockwise polygon)
    let mut against = on;
    against.reverse();
    frontage_flags(&block, &against, &mut flags);
    assert_eq!(flags, [false; 4]);
    // an end beyond the street edge's extent is no frontage
    let beyond = [
        [90_000, 0],
        [100_001, 0],
        [100_001, 20_000],
        [90_000, 20_000],
    ];
    frontage_flags(&block, &beyond, &mut flags);
    assert_eq!(flags, [false; 4]);
    // two frontage edges on one street edge are summed, each length rounded on its own
    let two = [
        [0, 0],
        [10_000, 0],
        [20_000, 0],
        [20_000, 9_000],
        [0, 9_000],
    ];
    frontage_flags(&block, &two, &mut flags);
    assert_eq!(flags, [true, true, false, false, false]);
    assert_eq!(frontage_length(&two, &flags), 20_000);
}

// ---------------------------------------------------------------------------------------------
// The test blocks and the prototype's stored results.
// ---------------------------------------------------------------------------------------------

#[test]
fn the_test_blocks_load_and_take_normal_form() {
    let blocks = test_blocks();
    assert_eq!(blocks.len(), 299);
    let mut groups = std::collections::BTreeMap::new();
    let (mut vertices, mut sides) = (0, 0);
    for b in blocks {
        *groups.entry(b.group.as_str()).or_insert(0) += 1;
        let block = b.block().unwrap_or_else(|e| panic!("{}: {e}", b.name));
        assert!(twice_area(block.outline()) > 0, "{}", b.name);
        assert_eq!(
            block.outline().iter().min(),
            Some(&block.outline()[0]),
            "{}",
            b.name
        );
        assert!(is_simple(block.outline()), "{}", b.name);
        vertices += block.outline().len();
        sides += block.sides().len();
        // sides are in the order of their start vertices
        let starts: Vec<Point> = block
            .sides()
            .iter()
            .map(|s| block.outline()[s.first_edge as usize])
            .collect();
        assert!(starts.windows(2).all(|w| w[0] < w[1]), "{}", b.name);
    }
    let want = [
        ("city", 32),
        ("house", 120),
        ("industry", 32),
        ("inner", 16),
        ("named4", 12),
        ("named8", 12),
        ("shop", 32),
        ("stub9", 43),
    ];
    assert_eq!(groups.into_iter().collect::<Vec<_>>(), want);
    assert_eq!((vertices, sides), (17_179, 1_124));
    // names are unique, and the key of a surveyed block is the hash of its ids
    let mut names: Vec<&str> = blocks.iter().map(|b| b.name.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), 299);
    assert_eq!(test_block("297_025_0035").key, survey_key("297", 25, 35));
    assert_eq!(test_block("outside_13_26120").key, generated_key());
}

#[test]
fn the_expected_results_are_whole_and_their_list_hashes_are_the_prototypes() {
    let blocks = test_blocks();
    let exp = expected();
    assert_eq!(exp.blocks.len(), blocks.len());
    for (b, (name, _)) in blocks.iter().zip(&exp.blocks) {
        assert_eq!(&b.name, name);
    }
    // the list hash is FNV-1a over the blocks' hashes as hex digits: recomputed here from the
    // per-block hashes and compared with what the prototype printed
    for p in TestProfile::ALL {
        let list = exp.lists[p as usize];
        let column = || exp.blocks.iter().map(|(_, row)| row[p as usize]);
        assert_eq!(list.blocks as usize, blocks.len());
        assert_eq!(
            list.parcels,
            column().map(|r| r.parcels).sum::<u32>(),
            "{}",
            p.name()
        );
        assert_eq!(
            list.hash,
            list_hash(column().map(|r| r.hash)),
            "{}",
            p.name()
        );
    }
    let lists: Vec<(u32, u64)> = exp.lists.iter().map(|l| (l.parcels, l.hash)).collect();
    let want = [
        (2_913, 0x5e77_ec52_d15a_cb13),
        (1_712, 0xf305_a1fd_8fe8_5276),
        (1_503, 0xba9d_6dd1_4c7b_9451),
        (1_239, 0x7ce0_debd_274c_52e1),
    ];
    assert_eq!(lists, want);
    // a block with no parcels has the hash of an empty text
    let empty = exp
        .blocks
        .iter()
        .flat_map(|(_, row)| row.iter())
        .filter(|r| r.parcels == 0);
    for r in empty {
        assert_eq!(r.hash, block_hash(&[]));
    }
}

#[test]
fn the_stored_prototype_results_pass_both_checks_and_hash_as_recorded() {
    let exp = expected();
    let (mut results, mut parcels, mut built_parcels) = (0, 0, 0);
    let mut kinds = [0; 3];
    for r in stored_results() {
        let block = test_block(&r.block).block().expect("a valid block");
        let profile = r.profile.profile();
        // the recomputed hash, the hash stored with the parcels and the hash of the list run
        let (_, row) = exp
            .blocks
            .iter()
            .find(|(n, _)| n == &r.block)
            .expect("in expected.txt");
        assert_eq!(
            block_hash(&r.parcels),
            r.hash,
            "{} {}",
            r.block,
            r.profile.name()
        );
        assert_eq!(
            row[r.profile as usize].hash,
            r.hash,
            "{} {}",
            r.block,
            r.profile.name()
        );
        assert_eq!(row[r.profile as usize].parcels as usize, r.parcels.len());
        // the kernel's checker
        let v = check_parcels(&block, &profile, &r.parcels);
        assert_eq!(v, Violations::default(), "{} {}", r.block, r.profile.name());
        // the separate check
        let s = slab_report(&block, &r.parcels);
        assert!(s.is_clean(), "{} {}: {s:?}", r.block, r.profile.name());
        // A third of the parcels built (by a hash of their place in the list): the built ones
        // must not disturb either check, and their hash lines follow the free ones.
        let mut free: Vec<Parcel> = Vec::new();
        let mut built: Vec<Parcel> = Vec::new();
        for (i, p) in r.parcels.iter().enumerate() {
            if mix(block.key() ^ i as u64).is_multiple_of(3) {
                built.push(Parcel::built(&BuiltParcel {
                    polygon: p.polygon.clone(),
                }));
            } else {
                free.push(p.clone());
            }
        }
        built_parcels += built.len();
        free.extend(built);
        assert_eq!(
            check_parcels(&block, &profile, &free),
            Violations::default()
        );
        assert!(slab_report(&block, &free).is_clean());
        results += 1;
        parcels += r.parcels.len();
        for p in &r.parcels {
            kinds[match p.kind {
                ParcelKind::Strip => 0,
                ParcelKind::DeadEnd => 1,
                _ => 2,
            }] += 1;
        }
    }
    assert_eq!((results, parcels, built_parcels), (80, 614, 195));
    assert_eq!(kinds, [398, 4, 212]);
}

// ---------------------------------------------------------------------------------------------
// The audit: the exact tests against the separate check on generated cases
// (`docs/parcels.md` section 13, item 5).
// ---------------------------------------------------------------------------------------------

/// Areas the separate check's rounding can make out of nothing stay far under this.
const NOISE_MM2: f64 = 0.01;

/// One lattice unit of the small audit polygons, in millimetres. A coordinate runs from 0 to 8
/// units, so that vertices on edges, shared corners and collinear edges are common; at a metre
/// per unit any area two such polygons really share is far over the tolerance.
const UNIT_MM: i64 = 1_000;

// A small random polygon: 3 to 7 points on a lattice of `g + 1` values each way, three times
// in four ordered round their centre (mostly simple), else left as drawn (mostly not).
fn lattice_polygon(r: &mut Rng, g: i64) -> Vec<Point> {
    let k = 3 + r.below(5) as usize;
    let mut p: Vec<Point> = (0..k)
        .map(|_| [r.below(g as u64 + 1) as i64, r.below(g as u64 + 1) as i64])
        .collect();
    if r.below(4) != 0 {
        sort_round_centre(&mut p);
    }
    close_up(&mut p);
    p
}

// Orders points by their angle round a point just off their mean (so no point is the centre
// and no two halves tie), from -180 to 180 degrees. Exact: the vectors are scaled to integers.
fn sort_round_centre(p: &mut [Point]) {
    let k = p.len() as i64;
    let (sx, sy): (i64, i64) = p.iter().fold((0, 0), |s, q| (s.0 + q[0], s.1 + q[1]));
    // 1000 k (q - centre), with the centre at the mean + (0.013, 0.007)
    let arm = |q: Point| {
        [
            1000 * (k * q[0] - sx) - 13 * k,
            1000 * (k * q[1] - sy) - 7 * k,
        ]
    };
    p.sort_by(|&u, &w| {
        let (a, b) = (arm(u), arm(w));
        // the lower half plane comes first; within a half plane the angle grows to the left
        (a[1] > 0).cmp(&(b[1] > 0)).then(0.cmp(&cross(a, b)))
    });
}

// Takes out repeated neighbours, the closing point included.
fn close_up(p: &mut Vec<Point>) {
    p.dedup();
    if p.len() > 1 && p[0] == p[p.len() - 1] {
        p.pop();
    }
}

fn gcd(dx: i64, dy: i64) -> i64 {
    let (mut x, mut y) = (dx.abs(), dy.abs());
    while y != 0 {
        let t = x % y;
        x = y;
        y = t;
    }
    x.max(1)
}

// One pair of small lattice polygons, by one of four makers: 0 two free polygons; 1 and 2 the
// second built on the first (its vertices are the first's vertices, lattice points on its
// edges, lattice points on its edge lines beyond the edge, or free points; in 2 ordered round
// their centre); 3 a pinwheel under a random shear, turn and scale with extra vertices on its
// edges.
fn lattice_pair(r: &mut Rng) -> (u64, Vec<Point>, Vec<Point>) {
    let g = 2 + r.below(7) as i64;
    let maker = r.below(4);
    let (pa, pb) = match maker {
        0 => {
            let pa = lattice_polygon(r, g);
            (pa, lattice_polygon(r, g))
        }
        1 | 2 => {
            let pa = lattice_polygon(r, g);
            let n = pa.len();
            let k = 3 + r.below(4) as usize;
            let mut pb: Vec<Point> = vec![];
            for _ in 0..k {
                let e = r.below(n as u64) as usize;
                let (u, w) = (pa[e], pa[(e + 1) % n]);
                let (dx, dy) = (w[0] - u[0], w[1] - u[1]);
                let gc = gcd(dx, dy);
                pb.push(match r.below(4) {
                    0 => u,
                    1 => {
                        let t = r.below(gc as u64 + 1) as i64;
                        [u[0] + dx / gc * t, u[1] + dy / gc * t]
                    }
                    2 => {
                        let t = r.below(3 * gc as u64 + 1) as i64 - gc;
                        [u[0] + dx / gc * t, u[1] + dy / gc * t]
                    }
                    _ => [r.below(g as u64 + 1) as i64, r.below(g as u64 + 1) as i64],
                });
            }
            if maker == 2 {
                sort_round_centre(&mut pb);
            }
            close_up(&mut pb);
            (pa, pb)
        }
        _ => {
            let l: Vec<i64> = (0..4).map(|_| 1 + r.below(5) as i64).collect();
            let mut pa: Vec<Point> = vec![[1, 0], [1, l[1]], [0, 1], [0, 1 - l[3]]];
            let mut pb: Vec<Point> = vec![[0, 0], [l[0], 0], [1, 1], [1 - l[2], 1]];
            let scale = 1 + r.below(3) as i64;
            let (shear_x, shear_y) = (r.below(3) as i64 - 1, r.below(3) as i64 - 1);
            let turns = r.below(4);
            let map = |q: Point| -> Point {
                let (mut x, mut y) = (q[0] * scale, q[1] * scale);
                x += shear_x * y;
                y += shear_y * x;
                for _ in 0..turns {
                    (x, y) = (-y, x);
                }
                [x, y]
            };
            for q in pa.iter_mut().chain(pb.iter_mut()) {
                *q = map(*q);
            }
            for p in [&mut pa, &mut pb] {
                if scale > 1 && r.below(2) == 0 {
                    let n = p.len();
                    let e = r.below(n as u64) as usize;
                    let (u, w) = (p[e], p[(e + 1) % n]);
                    let (dx, dy) = (w[0] - u[0], w[1] - u[1]);
                    let gc = gcd(dx, dy);
                    if gc > 1 {
                        let t = 1 + r.below(gc as u64 - 1) as i64;
                        p.insert(e + 1, [u[0] + dx / gc * t, u[1] + dy / gc * t]);
                    }
                }
            }
            (pa, pb)
        }
    };
    let metres = |p: Vec<Point>| {
        p.into_iter()
            .map(|q| [q[0] * UNIT_MM, q[1] * UNIT_MM])
            .collect()
    };
    (maker, metres(pa), metres(pb))
}

// A generated block as land, and a polygon made on it: its vertices are land vertices, points
// of land edges rounded inward, the same moved by up to 2 mm, middles of two land vertices, or
// free points of the land's box; ordered round their centre. Coordinates are those of real
// blocks (hundreds of metres), so the exact tests run at their full number sizes.
fn land_case(r: &mut Rng) -> Option<(Vec<Point>, Vec<Point>)> {
    let raw: RawBlock = generated_block(r)?;
    if raw.outline.len() > 80 {
        return None;
    }
    let mut land = raw.outline;
    if twice_area(&land) < 0 {
        land.reverse();
    }
    let n = land.len();
    let (mut lo, mut hi) = ([i64::MAX; 2], [i64::MIN; 2]);
    for p in &land {
        for c in 0..2 {
            lo[c] = lo[c].min(p[c]);
            hi[c] = hi[c].max(p[c]);
        }
    }
    let k = 3 + r.below(4) as usize;
    let mut poly: Vec<Point> = Vec::with_capacity(k);
    for _ in 0..k {
        let e = r.below(n as u64) as usize;
        let (a, b) = (land[e], land[(e + 1) % n]);
        let on_edge = |r: &mut Rng| {
            // the point at a random 1/1024th of the edge, rounded inward
            let t = r.below(1025) as i128;
            let d = sub(b, a);
            round_inward(
                [
                    a[0] as i128 * 1024 + d[0] as i128 * t,
                    a[1] as i128 * 1024 + d[1] as i128 * t,
                ],
                1024,
                a,
                b,
            )
        };
        poly.push(match r.below(5) {
            0 => a,
            1 => on_edge(r),
            2 => {
                let q = on_edge(r);
                [q[0] + r.below(5) as i64 - 2, q[1] + r.below(5) as i64 - 2]
            }
            3 => {
                let o = land[r.below(n as u64) as usize];
                [(a[0] + o[0]).div_euclid(2), (a[1] + o[1]).div_euclid(2)]
            }
            _ => [
                lo[0] + r.below((hi[0] - lo[0] + 1) as u64) as i64,
                lo[1] + r.below((hi[1] - lo[1] + 1) as u64) as i64,
            ],
        });
    }
    sort_round_centre(&mut poly);
    close_up(&mut poly);
    Some((land, poly))
}

/// What a sweep of the audit counted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct AuditCounts {
    /// Cases drawn.
    cases: u64,
    /// Polygons tested for being simple; those the exact test calls simple.
    polygons: u64,
    simple: u64,
    /// Pairs of two simple polygons: compared for overlap both ways and for inside both ways.
    pairs: u64,
    /// Pairs the exact test says share area; pairs where it says one is inside the other.
    overlapping: u64,
    inside: u64,
    /// Pairs on which the test without the cut at vertices would have been wrong.
    old_overlap_wrong: u64,
    old_inside_wrong: u64,
    /// Answers the separate check cannot judge: the exact test says "shares area" or "not
    /// inside" and the measured area is within the tolerance.
    in_band: u64,
    /// Those of them where the measured area is under the separate check's own rounding.
    in_band_unmeasured: u64,
    /// Answers on which the exact test and the separate check differ.
    disagree: u64,
}

// Sets the exact tests against the separate check on one pair of polygons. `strict`: any area
// the pair really shares is far over the tolerance (lattice polygons at a metre per unit), so
// an exact "shares area" must be measured over the tolerance too; otherwise such an answer
// with a measured area within the tolerance is in the band.
fn audit_pair(a: &[Point], b: &[Point], strict: bool, c: &mut AuditCounts) -> Result<(), String> {
    let mut oriented: Vec<Vec<Point>> = Vec::with_capacity(2);
    for p in [a, b] {
        c.polygons += 1;
        let simple = p.len() >= 3 && is_simple(p);
        let mut q = p.to_vec();
        if twice_area(&q) < 0 {
            q.reverse();
        }
        // a polygon that crosses itself covers more land than its signed area; the exact test
        // must not call such a polygon simple
        let defect = slab_check::area_defect(&q);
        if simple {
            c.simple += 1;
            if defect.abs() > NOISE_MM2 {
                c.disagree += 1;
                return Err(format!(
                    "simple by the exact test, area defect {defect}: {p:?}"
                ));
            }
        }
        oriented.push(q);
        if !simple {
            return Ok(());
        }
    }
    let (a, b) = (&oriented[0], &oriented[1]);
    c.pairs += 1;
    let areas = slab_check::pair_areas(a, b);

    let exact = polygons_overlap(a, b);
    if exact != polygons_overlap(b, a) {
        c.disagree += 1;
        return Err(format!("overlap is not the same both ways: {a:?} {b:?}"));
    }
    c.overlapping += exact as u64;
    c.old_overlap_wrong += (exact != overlap_without_the_cut(a, b)) as u64;
    let mut judge = |exact_fault: bool, area: f64, what: &str| -> Result<(), String> {
        let agree = if exact_fault {
            if area <= TOLERANCE_MM2 && !strict {
                c.in_band += 1;
                c.in_band_unmeasured += (area <= NOISE_MM2) as u64;
                return Ok(());
            }
            area > TOLERANCE_MM2
        } else {
            area <= NOISE_MM2
        };
        if agree {
            return Ok(());
        }
        c.disagree += 1;
        Err(format!(
            "{what}: exact {exact_fault}, measured {area} mm2: {a:?} {b:?}"
        ))
    };
    judge(exact, areas.shared, "overlap")?;
    for (land, p, outside) in [(a, b, areas.only_b), (b, a, areas.only_a)] {
        let exact = inside_land(land, p);
        c.inside += exact as u64;
        c.old_inside_wrong += (exact != inside_without_the_cut(land, p)) as u64;
        judge(!exact, outside, "outside")?;
    }
    Ok(())
}

// The audit sweep: `lattice` cases of small lattice polygon pairs and `land` cases of a
// polygon on a generated block. Every disagreement is collected in full.
fn audit_sweep(seed: u64, lattice: u64, land: u64) -> (AuditCounts, AuditCounts, Vec<String>) {
    let mut small = AuditCounts::default();
    let mut large = AuditCounts::default();
    let mut faults = Vec::new();
    for case in 0..lattice {
        let mut r = Rng::for_case(seed, case);
        let (maker, a, b) = lattice_pair(&mut r);
        small.cases += 1;
        if let Err(e) = audit_pair(&a, &b, true, &mut small) {
            faults.push(format!("lattice case {case} (maker {maker}): {e}"));
        }
    }
    for case in 0..land {
        let mut r = Rng::for_case(seed + 1, case);
        large.cases += 1;
        let Some((block, polygon)) = land_case(&mut r) else {
            continue;
        };
        if let Err(e) = audit_pair(&block, &polygon, false, &mut large) {
            faults.push(format!("land case {case}: {e}"));
        }
    }
    (small, large, faults)
}

#[test]
fn the_exact_tests_agree_with_the_separate_check_on_generated_cases() {
    let (small, large, faults) = audit_sweep(41, 6_000, 1_500);
    assert!(faults.is_empty(), "{faults:#?}");
    assert_eq!((small.disagree, large.disagree, small.in_band), (0, 0, 0));
    // the cases reach what they are aimed at: the old tests would have been wrong on some
    assert!(
        small.old_overlap_wrong > 100 && small.old_inside_wrong > 0,
        "{small:?}"
    );
    assert!(
        small.overlapping > 1_000 && small.inside > 100 && large.pairs > 500,
        "{small:?}"
    );
}

/// The full sweep of `PARCEL-02` (bar A4): 120,000 lattice pairs and 30,000 polygons on
/// generated blocks. Run once per change of the exact tests:
/// `cargo test --release --lib parcels::tests::audit_sweep_full -- --ignored`.
/// The counts are recorded here and in `docs/parcels.md` section 13.
#[test]
#[ignore = "long sweep; run by hand when the exact tests change"]
fn audit_sweep_full() {
    let (small, large, faults) = audit_sweep(41, 120_000, 30_000);
    assert!(faults.is_empty(), "{faults:#?}");
    assert_eq!((small, large), (AUDIT_SMALL, AUDIT_LARGE));
}

// Recorded 2026-12-05 (test profile and release give the same counts; they are integers of a
// seeded run).
const AUDIT_SMALL: AuditCounts = AuditCounts {
    cases: 120_000,
    polygons: 221_851,
    simple: 180_918,
    pairs: 79_067,
    overlapping: 72_837,
    inside: 12_732,
    old_overlap_wrong: 10_065,
    old_inside_wrong: 17,
    in_band: 0,
    in_band_unmeasured: 0,
    disagree: 0,
};

const AUDIT_LARGE: AuditCounts = AuditCounts {
    cases: 30_000,
    polygons: 48_452,
    simple: 48_238,
    pairs: 24_012,
    overlapping: 23_918,
    inside: 7_034,
    old_overlap_wrong: 0,
    old_inside_wrong: 2,
    in_band: 1_284,
    in_band_unmeasured: 213,
    disagree: 0,
};
