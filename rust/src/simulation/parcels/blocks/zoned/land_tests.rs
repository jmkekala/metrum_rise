// SPDX-License-Identifier: GPL-3.0-or-later

//! Round PA44c (`PARCEL-44`): the closed-land test's plain case against the overlay alone.

use super::super::super::book::fixtures::{fill, grid_city};
use super::super::super::frontage::LineValue;
use super::super::super::land_use::LandUse;
use super::super::super::types::Point;
use super::super::large::Cell;
use super::super::loops::{Loop, LoopClass, bounds_of};
use super::super::{BlockLand, WorldFrame};
use super::ZonedCounters;
use super::land::{in_closed_land, in_closed_land_by_overlay};

// A loop of `class` through `points` (metres), as the closed-land test reads it: its class and
// its points.
fn a_loop(class: LoopClass, points: &[(i64, i64)]) -> Loop {
    let points: Vec<Point> = points.iter().map(|&(x, y)| [x * 1000, y * 1000]).collect();
    Loop {
        class,
        bounds: bounds_of(&points),
        at: points.iter().copied().min().unwrap_or([0, 0]),
        points,
        edges: Vec::new(),
        passes: Vec::new(),
        owners: Vec::new(),
        smallest_node: 0,
        islands: Vec::new(),
        island_lost: false,
    }
}

// A square from `(a, a)` to `(b, b)` metres, clockwise (a ring's way) or counter-clockwise.
fn square(class: LoopClass, a: i64, b: i64, clockwise: bool) -> Loop {
    let mut points = vec![(a, a), (b, a), (b, b), (a, b)];
    if clockwise {
        points.reverse();
    }
    a_loop(class, &points)
}

// Both forms on `polygon`: the answers, and the overlays the plain-case form ran.
fn both(rings: &[Loop], polygon: &[Point]) -> (bool, bool, u64) {
    let world = WorldFrame::new((0.0, 0.0), (4096.0, 4096.0));
    let rings_of = |_: Cell| rings.iter().collect::<Vec<&Loop>>();
    let (mut fast, mut slow) = (ZonedCounters::default(), ZonedCounters::default());
    let answer = in_closed_land(&rings_of, &world, polygon, &mut fast);
    let overlay = in_closed_land_by_overlay(&rings_of, &world, polygon, &mut slow);
    (answer, overlay, fast.closed_overlays)
}

// A rectangle from `(x0, y0)` to `(x1, y1)` millimetres, counter-clockwise or clockwise.
fn rectangle(x0: i64, y0: i64, x1: i64, y1: i64, clockwise: bool) -> Vec<Point> {
    let mut r = vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
    if clockwise {
        r.reverse();
    }
    r
}

/// The plain case equals the overlay on hand-made and generated polygons against a closed
/// block's ring (0 to 100 m, clockwise) with an island loop (40 to 80 m, counter-clockwise), a
/// closed block inside the island (50 to 70 m, clockwise) and an L-shaped block apart (130 to
/// 200 m less its north-west quarter): strictly inside, outside, crossing, touching at a vertex,
/// sharing an edge, two edges at a corner, a polygon vertex on a ring edge, a ring vertex on a
/// polygon edge, overlapping along an edge, in the island, touching the island from outside or
/// from inside, in the block inside the island, holding the island or the inner block, either
/// winding. The cases inside whose inside no loop enters run no overlay.
#[test]
fn the_plain_case_equals_the_overlay() {
    let rings = vec![
        square(LoopClass::ClosedBlock, 0, 100, true),
        square(LoopClass::EnclosedIsland, 40, 80, false),
        square(LoopClass::ClosedBlock, 50, 70, true),
        a_loop(
            LoopClass::ClosedBlock,
            &[(130, 165), (165, 165), (165, 200), (200, 200), (200, 130), (130, 130)],
        ),
    ];
    let m = |v: i64| v * 1000;
    // (name, polygon, the answer, whether the plain case answers it)
    let cases: Vec<(&str, Vec<Point>, bool, bool)> = vec![
        ("strictly inside", rectangle(m(10), m(10), m(20), m(30), false), true, true),
        ("strictly inside, clockwise", rectangle(m(10), m(10), m(20), m(30), true), true, true),
        ("inside the block inside the island", rectangle(m(55), m(55), m(60), m(60), false), true, true),
        ("inside the L block", rectangle(m(170), m(140), m(190), m(190), true), true, true),
        ("strictly outside", rectangle(m(105), m(10), m(120), m(20), false), false, false),
        ("in the island", rectangle(m(42), m(42), m(48), m(48), false), false, false),
        ("crossing the ring", rectangle(m(90), m(10), m(110), m(20), false), false, false),
        ("touching the ring at a vertex", vec![[m(100), m(100)], [m(90), m(95)], [m(95), m(90)]], true, true),
        ("touching at a vertex from outside", vec![[m(100), m(100)], [m(110), m(105)], [m(105), m(110)]], false, false),
        ("front on the ring", rectangle(m(0), m(10), m(10), m(20), false), true, true),
        ("front on the ring, clockwise", rectangle(m(0), m(10), m(10), m(20), true), true, true),
        ("two edges on the ring at a corner", rectangle(m(0), m(0), m(10), m(10), true), true, true),
        ("a vertex on a ring edge", vec![[m(0), m(50)], [m(10), m(45)], [m(10), m(55)]], true, true),
        ("a ring vertex on an edge", vec![[m(150), m(150)], [m(190), m(150)], [m(190), m(190)]], true, true),
        ("a ring vertex on an edge, outside", vec![[m(95), m(105)], [m(105), m(95)], [m(110), m(110)]], false, false),
        ("touching the island from outside", rectangle(m(20), m(50), m(40), m(60), false), true, true),
        ("the island touching from inside", rectangle(m(40), m(30), m(85), m(90), false), false, false),
        ("overlapping along an edge", rectangle(m(-5), m(10), m(5), m(20), true), false, false),
        ("holding the island", rectangle(m(30), m(30), m(90), m(90), false), false, false),
        ("holding the inner block in the island", rectangle(m(45), m(45), m(75), m(75), false), false, false),
        ("holding everything", rectangle(m(-10), m(-10), m(210), m(210), false), false, false),
        ("a sliver on the ring", rectangle(m(10), -1, m(20), m(10), false), true, false),
    ];
    for (name, polygon, answer, plain) in &cases {
        let (fast, overlay, ran) = both(&rings, polygon);
        assert_eq!(fast, overlay, "{name}: the two forms");
        assert_eq!(fast, *answer, "{name}: the answer");
        if *plain {
            assert_eq!(ran, 0, "{name}: no overlay");
        }
    }

    // Generated: rectangles and triangles on a 5 m lattice over the rings, a fixed seed, half
    // of them clockwise; the lattice makes touches, shared edges and collinear overlaps common.
    let mut state: u64 = 0x5eed_0a44c;
    let mut next = |n: i64| {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((state >> 33) % n as u64) as i64
    };
    let (mut total, mut plain, mut inside) = (0, 0, 0);
    for k in 0..3000 {
        let at = |v: i64| m(5 * v - 10);
        let (x, y) = (next(45), next(45));
        let polygon = if k % 3 == 0 {
            let mut t = vec![[at(x), at(y)], [at(x + 1 + next(6)), at(y + next(6))], [at(x + next(6)), at(y + 1 + next(6))]];
            if next(2) == 0 {
                t.reverse();
            }
            t
        } else {
            rectangle(at(x), at(y), at(x + 1 + next(8)), at(y + 1 + next(8)), next(2) == 0)
        };
        let (fast, overlay, ran) = both(&rings, &polygon);
        assert_eq!(fast, overlay, "generated {k}: {polygon:?}");
        total += 1;
        inside += usize::from(fast);
        plain += usize::from(fast && ran == 0);
    }
    eprintln!("PA44c generated: {total} polygons, {inside} inside, {plain} of them with no overlay");
    assert!(plain > 0, "{plain} plain of {inside} inside");
}

/// The plain case equals the overlay on every free parcel of the grid city's nine closed blocks
/// zoned for houses (the shapes built parcels take, their fronts on the blocks' rings), and at
/// least 95 % of those inside closed land are answered with no overlay.
#[test]
fn the_plain_case_answers_the_grid_citys_parcels() {
    let mut core = grid_city();
    for x in [-100.0, 0.0, 100.0] {
        for z in [-100.0, 0.0, 100.0] {
            fill(&mut core, LineValue::Land(LandUse::ResidentialLow), x, z);
        }
    }
    core.adopt_book_and_seal_take();
    let book = &core.parcels;
    let store = book.store();
    let (mut total, mut inside, mut plain) = (0usize, 0usize, 0usize);
    for (key, _) in book.painted_blocks() {
        if book.block(key).is_none_or(|b| b.land != BlockLand::Closed) {
            continue;
        }
        for parcel in book.free_parcels(key) {
            let polygon = book.to_world(key, &parcel.polygon).expect("the block's frame");
            let [(fast, ran), (overlay, _)] = store.closed_land_both(&polygon);
            assert_eq!(fast, overlay, "block {key}: {polygon:?}");
            total += 1;
            inside += usize::from(fast);
            plain += usize::from(fast && ran == 0);
        }
    }
    eprintln!("PA44c grid city: {total} parcels in closed blocks, {inside} inside, {plain} with no overlay");
    assert!(total >= 72, "{total} parcels");
    assert!(plain * 100 >= inside * 95, "{plain} of {inside} with no overlay");
}
