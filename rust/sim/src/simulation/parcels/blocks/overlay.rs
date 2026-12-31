// SPDX-License-Identifier: GPL-3.0-or-later

//! The one polygon overlay the block maker uses: `subject` less `clip` on the millimetre
//! lattice, through the crate's integer overlay (`i_overlay`), with every setting pinned
//! (`docs/parcels.md` sections 3.5 and 3.14).
//!
//! What the tests beside this file establish about it: the result does not depend on the order
//! of the contours or on where a contour starts; every vertex of the result is an input vertex
//! or the rounded crossing of two input edges; and land that touches itself at one point comes
//! out as separate simple contours.

pub(in crate::simulation::parcels) mod split;

use self::split::{crowded, split_ahead};
use super::super::types::Point;
use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay::{ContourDirection, IntOverlayOptions, Overlay, ShapeType};
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::core::solver::{Precision, Solver, Strategy};
use i_overlay::i_float::int::point::IntPoint;

/// Greatest distance of a contour vertex from the overlay's origin, on either axis: the overlay
/// computes in 32-bit coordinates whose products must stay in 64 bits.
pub(super) const OVERLAY_EXTENT_MM: i64 = 1 << 29;

/// One connected part of an overlay's result.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Shape {
    /// The outer boundary, counter-clockwise (positive area), starting at its smallest vertex.
    pub(crate) outer: Vec<Point>,
    /// The holes, clockwise, each starting at its smallest vertex, in ascending order.
    pub(crate) holes: Vec<Vec<Point>>,
}

// Collinear vertices are kept on the way in and out: a vertex where a street edge ends and a
// land edge begins may lie in one line with both, and the labels need it. Extraction is the
// crate's OGC form, which gives land that touches itself at one point as separate contours.
const OPTIONS: IntOverlayOptions = IntOverlayOptions {
    preserve_input_collinear: true,
    output_direction: ContourDirection::CounterClockwise,
    preserve_output_collinear: true,
    min_output_area: 0,
    ogc: true,
};

// One strategy and one snapping radius for every input size, on the calling thread: the
// crate's automatic choice changes its method with the number of edges.
const SOLVER: Solver = Solver {
    strategy: Strategy::List,
    precision: Precision::ABSOLUTE,
    multithreading: None,
};

/// `subject` less `clip`, both read by the non-zero winding rule: a contour that runs
/// counter-clockwise adds one to the winding of the points inside it, a clockwise one takes one
/// away, and a point belongs to a set when its winding is not zero.
///
/// Coordinates are taken relative to `origin` and must lie within [`OVERLAY_EXTENT_MM`] of it.
/// The result is in the same coordinates as the input, in one normal form: every contour starts
/// at its smallest vertex, holes ascend, shapes ascend. Returns `None` when a coordinate is out
/// of range.
///
/// For `n` input edges and `k` crossings: the split of the crossings ([`split::split_ahead`]) and
/// one pass of the crate's list solver over the `n + k` segments it leaves, or, for contours that
/// are not crowded ([`split::crowded`]), the crate's passes over those few; the crate's sweep of
/// them, `O((n + k) log n)`, and the sort of the result.
pub(in crate::simulation::parcels) fn difference(
    origin: Point,
    subject: &[Vec<Point>],
    clip: &[Vec<Point>],
) -> Option<Vec<Shape>> {
    overlay(origin, subject, clip, OverlayRule::Difference)
}

/// [`difference`] of borrowed contours: the same overlay, with no copy of them.
pub(crate) fn difference_of(
    origin: Point,
    subject: &[&[Point]],
    clip: &[&[Point]],
) -> Option<Vec<Shape>> {
    overlay(origin, subject, clip, OverlayRule::Difference)
}

/// What `subject` and `clip` share, read and given out as [`difference`] does.
pub(in crate::simulation::parcels) fn intersection(
    origin: Point,
    subject: &[Vec<Point>],
    clip: &[Vec<Point>],
) -> Option<Vec<Shape>> {
    overlay(origin, subject, clip, OverlayRule::Intersect)
}

// The contours are read as slices (`Vec<Point>` or `&[Point]`), so a caller need not copy
// contours it borrows. The crossings of crowded contours are split ahead of the library
// (`split`), which changes what it costs and not what it gives.
fn overlay<S: AsRef<[Point]>, C: AsRef<[Point]>>(
    origin: Point,
    subject: &[S],
    clip: &[C],
    rule: OverlayRule,
) -> Option<Vec<Shape>> {
    let contours = local(origin, subject, clip)?;
    let split = crowded(&contours).then(|| split_ahead(&contours)).flatten();
    Some(solve(origin, split.as_ref().unwrap_or(&contours), rule))
}

/// The contours of one overlay in its own coordinates, one after another.
#[derive(Default)]
pub(super) struct Contours {
    points: Vec<IntPoint>,
    // where each contour ends in `points`, and whether it is of the clip
    ends: Vec<(usize, bool)>,
}

impl Contours {
    // Each contour's points, and whether it is of the clip.
    fn iter(&self) -> impl Iterator<Item = (&[IntPoint], bool)> {
        let mut from = 0;
        self.ends.iter().map(move |&(to, clip)| {
            let contour = &self.points[from..to];
            from = to;
            (contour, clip)
        })
    }
}

/// The contours relative to `origin`; `None` when a coordinate is out of range. `O(n)`.
pub(super) fn local<S: AsRef<[Point]>, C: AsRef<[Point]>>(
    origin: Point,
    subject: &[S],
    clip: &[C],
) -> Option<Contours> {
    let subjects = subject.iter().map(|c| (c.as_ref(), false));
    let clips = clip.iter().map(|c| (c.as_ref(), true));
    let all = subjects.chain(clips);
    let mut contours = Contours {
        points: Vec::with_capacity(all.clone().map(|c| c.0.len()).sum()),
        ends: Vec::with_capacity(subject.len() + clip.len()),
    };
    for (contour, clip) in all {
        for p in contour {
            let (x, y) = (p[0] - origin[0], p[1] - origin[1]);
            if x.abs() > OVERLAY_EXTENT_MM || y.abs() > OVERLAY_EXTENT_MM {
                return None;
            }
            contours.points.push(IntPoint::new(x as i32, y as i32));
        }
        contours.ends.push((contours.points.len(), clip));
    }
    Some(contours)
}

/// The library's overlay of `contours`, its result in normal form.
pub(super) fn solve(origin: Point, contours: &Contours, rule: OverlayRule) -> Vec<Shape> {
    let mut overlay = Overlay::new_custom(contours.points.len(), OPTIONS, SOLVER);
    for (contour, clip) in contours.iter() {
        let role = if clip {
            ShapeType::Clip
        } else {
            ShapeType::Subject
        };
        overlay.add_contour(contour, role);
    }
    let world = |p: &IntPoint| [i64::from(p.x) + origin[0], i64::from(p.y) + origin[1]];
    let mut shapes: Vec<Shape> = overlay
        .overlay(rule, FillRule::NonZero)
        .iter()
        .filter_map(|shape| {
            let mut contours = shape
                .iter()
                .map(|contour| from_smallest(contour.iter().map(world).collect()));
            let outer = contours.next()?;
            let mut holes: Vec<Vec<Point>> = contours.collect();
            holes.sort_unstable();
            Some(Shape { outer, holes })
        })
        .collect();
    shapes.sort_unstable();
    shapes
}

// The contour turned to start at its smallest vertex. `O(n)`.
fn from_smallest(mut contour: Vec<Point>) -> Vec<Point> {
    let start = (0..contour.len()).min_by_key(|&i| contour[i]).unwrap_or(0);
    contour.rotate_left(start);
    contour
}
