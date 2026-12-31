// SPDX-License-Identifier: GPL-3.0-or-later

//! The order test of the integer overlay (`docs/parcels.md` section 3.14): the questions the
//! design left open before large land was built on it.

use super::super::generate::Rng;
use super::super::geom::{is_simple, twice_area};
use super::super::types::Point;
use super::overlay::split::split_ahead;
use super::overlay::{Shape, difference, local, solve};
use i_overlay::core::overlay_rule::OverlayRule;

// A rectangle of `w` by `h` at `at`, turned by the lattice direction `dir`: an apron-like
// quadrilateral with every corner on the lattice.
fn turned_rectangle(at: Point, dir: Point, w: i64, h: i64) -> Vec<Point> {
    let len = ((dir[0] * dir[0] + dir[1] * dir[1]) as f64).sqrt();
    let along = |d: i64| {
        [
            (dir[0] as f64 * d as f64 / len).round() as i64,
            (dir[1] as f64 * d as f64 / len).round() as i64,
        ]
    };
    let (u, v) = (along(w), along(h));
    // v turned a quarter to the left
    let v = [-v[1], v[0]];
    let mut quad = vec![
        at,
        [at[0] + u[0], at[1] + u[1]],
        [at[0] + u[0] + v[0], at[1] + u[1] + v[1]],
        [at[0] + v[0], at[1] + v[1]],
    ];
    if twice_area(&quad) < 0 {
        quad.reverse();
    }
    quad
}

fn random_case(r: &mut Rng) -> (Vec<Vec<Point>>, Vec<Vec<Point>>) {
    let mut quads = |count: u64, w: (u64, u64), h: (u64, u64)| -> Vec<Vec<Point>> {
        (0..count)
            .map(|_| {
                let at = [r.below(500_000) as i64, r.below(500_000) as i64];
                let dir = loop {
                    let d = [r.below(2001) as i64 - 1000, r.below(2001) as i64 - 1000];
                    if d != [0, 0] {
                        break d;
                    }
                };
                let w = (w.0 + r.below(w.1 - w.0)) as i64;
                let h = (h.0 + r.below(h.1 - h.0)) as i64;
                turned_rectangle(at, dir, w, h)
            })
            .collect()
    };
    // aprons: long and 60.5 m deep; road land: long and narrow
    let subject = quads(12, (20_000, 200_000), (60_499, 60_501));
    let clip = quads(8, (50_000, 400_000), (8_000, 20_000));
    (subject, clip)
}

// The same contours in another order, each started at another vertex.
fn rewritten(r: &mut Rng, contours: &[Vec<Point>]) -> Vec<Vec<Point>> {
    let mut out: Vec<Vec<Point>> = contours.to_vec();
    for i in (1..out.len()).rev() {
        out.swap(i, r.below(i as u64 + 1) as usize);
    }
    for contour in &mut out {
        let by = r.below(contour.len() as u64) as usize;
        contour.rotate_left(by);
    }
    out
}

// The exact crossing of two segments as floating-point numbers, when they cross.
fn crossing(a: Point, b: Point, c: Point, d: Point) -> Option<[f64; 2]> {
    let (r, s) = ([b[0] - a[0], b[1] - a[1]], [d[0] - c[0], d[1] - c[1]]);
    let den = (r[0] * s[1] - r[1] * s[0]) as f64;
    if den == 0.0 {
        return None;
    }
    let t = ((c[0] - a[0]) * s[1] - (c[1] - a[1]) * s[0]) as f64 / den;
    let u = ((c[0] - a[0]) * r[1] - (c[1] - a[1]) * r[0]) as f64 / den;
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u))
        .then(|| [a[0] as f64 + t * r[0] as f64, a[1] as f64 + t * r[1] as f64])
}

// How far the result's vertices that are no input vertices lie from the nearest exact crossing
// of two input edges, at most, in millimetres (the greater of the two axes).
fn greatest_rounding(inputs: &[&[Vec<Point>]], shapes: &[Shape]) -> f64 {
    let contours: Vec<&Vec<Point>> = inputs.iter().flat_map(|set| set.iter()).collect();
    let segments: Vec<(Point, Point)> = contours
        .iter()
        .flat_map(|c| (0..c.len()).map(|i| (c[i], c[(i + 1) % c.len()])))
        .collect();
    let mut worst: f64 = 0.0;
    for shape in shapes {
        for p in shape.outer.iter().chain(shape.holes.iter().flatten()) {
            if contours.iter().any(|c| c.contains(p)) {
                continue;
            }
            let mut nearest = f64::INFINITY;
            for (i, &(a, b)) in segments.iter().enumerate() {
                for &(c, d) in &segments[i + 1..] {
                    if let Some(x) = crossing(a, b, c, d) {
                        let off = (x[0] - p[0] as f64).abs().max((x[1] - p[1] as f64).abs());
                        nearest = nearest.min(off);
                    }
                }
            }
            worst = worst.max(nearest);
        }
    }
    worst
}

#[test]
fn the_overlay_gives_one_result_whatever_the_order_of_its_inputs() {
    let mut worst: f64 = 0.0;
    let mut vertices = 0;
    for case in 0..40 {
        let mut r = Rng::for_case(0xB2_0E, case);
        let (subject, clip) = random_case(&mut r);
        let want = difference([0, 0], &subject, &clip).expect("in range");
        assert!(!want.is_empty(), "case {case} has land");
        for shape in &want {
            assert!(twice_area(&shape.outer) > 0, "outer runs counter-clockwise");
            assert!(
                shape.holes.iter().all(|h| twice_area(h) < 0),
                "holes run clockwise"
            );
            vertices += shape.outer.len();
        }
        for turn in 0..6 {
            let (s, c) = (rewritten(&mut r, &subject), rewritten(&mut r, &clip));
            let got = difference([0, 0], &s, &c).expect("in range");
            assert_eq!(got, want, "case {case} turn {turn}");
        }
        // another origin moves nothing
        let got = difference([250_000, -77_000], &subject, &clip).expect("in range");
        assert_eq!(got, want, "case {case} origin");
        worst = worst.max(greatest_rounding(&[&subject, &clip], &want));
    }
    assert!(
        vertices > 1000,
        "the cases are not trivial: {vertices} vertices"
    );
    // a crossing is rounded to the lattice: at most one millimetre on either axis
    assert!(worst <= 1.0, "greatest rounding {worst} mm");
}

#[test]
fn aprons_that_meet_in_a_corner_stay_two_simple_contours() {
    let a = vec![[0, 0], [10_000, 0], [10_000, 10_000], [0, 10_000]];
    let b = vec![
        [10_000, 10_000],
        [20_000, 10_000],
        [20_000, 20_000],
        [10_000, 20_000],
    ];
    let shapes = difference([0, 0], &[a.clone(), b.clone()], &[]).expect("in range");
    assert_eq!(shapes.len(), 2);
    assert_eq!(shapes[0].outer, a);
    assert_eq!(shapes[1].outer, b);
}

#[test]
fn land_that_touches_itself_at_one_point_is_parted() {
    // a square less two triangles that meet at its middle: two triangles of land, tip to tip
    let square = vec![[0, 0], [20_000, 0], [20_000, 20_000], [0, 20_000]];
    let left = vec![[0, 0], [10_000, 10_000], [0, 20_000]];
    let right = vec![[20_000, 0], [20_000, 20_000], [10_000, 10_000]];
    let shapes =
        difference([0, 0], std::slice::from_ref(&square), &[left, right]).expect("in range");
    assert_eq!(shapes.len(), 2);
    for shape in &shapes {
        assert!(shape.holes.is_empty());
        assert_eq!(shape.outer.len(), 3);
        assert!(is_simple(&shape.outer));
    }

    // a square less a diamond that touches its lower edge at one point: the land goes round the
    // diamond and meets itself at that point. As one contour it would touch itself; the overlay
    // gives an outer contour and a hole.
    let diamond = vec![
        [10_000, 0],
        [15_000, 5_000],
        [10_000, 10_000],
        [5_000, 5_000],
    ];
    let shapes = difference([0, 0], &[square], &[diamond]).expect("in range");
    assert_eq!(shapes.len(), 1);
    assert_eq!(shapes[0].holes.len(), 1);
    assert!(is_simple(&shapes[0].outer));
    assert!(is_simple(&shapes[0].holes[0]));
}

#[test]
fn a_coordinate_out_of_range_is_refused() {
    let far = vec![[0, 0], [1 << 30, 0], [0, 10]];
    assert!(difference([0, 0], &[far], &[]).is_none());
}

// The aprons of a curb that hardly bends: `count` edges of 2 to 12 m whose directions differ by
// a few hundredths of a degree, each with a rectangle of its own depth on it, as a street's curb
// lays them. Their rears and sides cross at slivers, the crossings the overlay has to round
// again and again.
fn aprons(r: &mut Rng, count: u64) -> Vec<Vec<Point>> {
    let mut at = [r.below(50_000) as i64, r.below(50_000) as i64];
    let mut dir = [r.below(2001) as i64 - 1000, 1000];
    (0..count)
        .map(|_| {
            let (w, h) = (2_000 + r.below(10_000) as i64, 49_990 + r.below(20) as i64);
            let quad = turned_rectangle(at, dir, w, h);
            at = [at[0] + dir[0] * w / 1000, at[1] + dir[1] * w / 1000];
            dir[0] += r.below(5) as i64 - 2;
            quad
        })
        .collect()
}

// `PARCEL-106`: the crossings split ahead of the library change nothing it gives, on the turned
// rectangles of the order test and on the aprons of nearly straight curbs, for both rules.
#[test]
fn split_ahead_the_overlay_is_the_librarys_own() {
    let mut split = 0;
    for case in 0..60 {
        let mut r = Rng::for_case(0x106, case);
        let (subject, clip) = if case % 3 == 0 {
            random_case(&mut r)
        } else {
            (aprons(&mut r, 12), aprons(&mut r, 24))
        };
        let contours = local([0, 0], &subject, &clip).unwrap();
        // `None`: no two of the case's edges cross, and the contours are given as they are
        let Some(ahead) = split_ahead(&contours) else {
            continue;
        };
        split += 1;
        for rule in [OverlayRule::Difference, OverlayRule::Intersect] {
            let alone = solve([0, 0], &contours, rule);
            assert!(alone == solve([0, 0], &ahead, rule), "case {case}");
        }
        // nothing is left to split
        assert!(split_ahead(&ahead).is_none(), "case {case}");
    }
    assert_eq!(split, 58);
}
