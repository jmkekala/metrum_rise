// SPDX-License-Identifier: GPL-3.0-or-later

//! The wedge lots round a turning circle's rim (`ROAD-149`, `docs/parcels.md` section 7.3, "A
//! turning circle's rim"): how many equal pieces a stretch of rim is cut into, the radial side
//! lines between them, and the straight cut behind a lot. Integers only.

use super::prep::Prep;
use crate::simulation::parcels::box_split::cut::{CutScratch, Ring, TAG_CUT, cut_along_line};
use crate::simulation::parcels::geom::{cross, dot, isqrt, len2, sub, twice_area};
use crate::simulation::parcels::types::{Point, Profile};

/// The land kept behind the building rectangle's depth: 6 m, so a house lot is 28 m deep and holds
/// the deepest house plot (23.98 m) with its 4 m gap.
const BEHIND_MM: i64 = 6_000;
/// The most pieces a stretch of rim is cut into.
const MOST_PIECES: i64 = 16;

/// How many equal pieces the stretch `x ..= y` of the rim `si` round `centre` is cut into: the
/// most for which a building rectangle's width `W` stands at a piece's middle between radial side
/// lines, `2 Rb tan(angle / 2) >= W` with `Rb` the rim's radius. With the chord `c` from the
/// stretch's start to the end of its first piece that is `4 Rb^2 c^2 >= W^2 (4 Rb^2 - c^2)`,
/// exact. At least one, whatever its width; two pieces of any rim turn under a half turn each, so
/// the chord names the angle. `O(N log e)` for the `N <= 16` pieces of a rim of `e` edges.
pub(super) fn count(v: &Prep, si: usize, centre: Point, (x, y): (i64, i64)) -> i64 {
    let first = v.at(si, x).0;
    let w = i128::from(v.prof.rect_width);
    let r = 4 * len2(sub(first, centre));
    let wide = |n: i64| {
        let c = len2(sub(v.at(si, x + (y - x) / n).0, first));
        r * c >= w * w * (r - c)
    };
    let mut n = 1;
    while n < MOST_PIECES && wide(n + 1) {
        n += 1;
    }
    n
}

/// The direction of the side line at the point `p` of a rim round `centre`: away from the centre,
/// longer than any side line, so the line has no point of its own between its ends. `O(1)`.
pub(super) fn radial(p: Point, centre: Point, prof: &Profile) -> Point {
    let u = sub(p, centre);
    let k = 2 * prof.depth / (isqrt(len2(u) as u128) as i64).max(1) + 1;
    [u[0] * k, u[1] * k]
}

/// The lot `poly` of a rim, whose curb is its vertices up to `last` and which stands on the chord
/// from its first vertex to there, cut straight across: parallel to the chord, `D + 6 m` behind the
/// curb's highest vertex. A lot still over the re-cut limit, a wide fan on a part of a rim, is also
/// cut square to the chord at half the greatest width from its middle, on each side on which the
/// whole curb lies before that line. The land beyond is in no lot. `None` when nothing is cut.
///
/// At most three cuts of `box_split::cut::cut_along_line`: `O(n log n + n^2)` for `n` vertices.
pub(super) fn cut_back(
    poly: &[Point],
    last: Point,
    prof: &Profile,
    scratch: &mut CutScratch,
) -> Option<Vec<Point>> {
    let first = poly[0];
    let curb = 1 + poly.iter().position(|&p| p == last)?;
    let u = sub(last, first);
    let l2 = len2(u);
    if l2 == 0 {
        return None;
    }
    // `mm` millimetres in the chord's frame, rounded up
    let frame = |mm: i64| isqrt((i128::from(mm) * i128::from(mm) * l2) as u128) as i128 + 1;
    let top = poly[..curb].iter().map(|&p| cross(u, p)).max()?;
    let behind = top + frame(prof.rect_depth + BEHIND_MM);
    let mut out = keep_below(poly, first, (u, 1), behind, scratch);
    let area = |cut: &Option<Vec<Point>>| twice_area(cut.as_deref().unwrap_or(poly));
    if area(&out) > 2 * i128::from(prof.greatest_area) {
        let half = frame(prof.greatest_width / 2);
        for u in [u, [-u[0], -u[1]]] {
            let line = (dot(u, first) + dot(u, last)).div_euclid(2) + half;
            if poly[..curb].iter().any(|&p| dot(u, p) >= line) {
                continue;
            }
            let from = out.as_deref().unwrap_or(poly);
            if let Some(cut) = keep_below(from, first, (u, 0), line, scratch) {
                out = Some(cut);
            }
        }
    }
    out
}

// The piece of `poly` at its vertex `first` below the line `line` of the axis `axis` of `u`
// (0: along `u`, 1: across it), from that vertex on; `None` when the line does not cut `poly`.
fn keep_below(
    poly: &[Point],
    first: Point,
    (u, axis): (Point, usize),
    line: i128,
    scratch: &mut CutScratch,
) -> Option<Vec<Point>> {
    let ring = Ring {
        points: poly.to_vec(),
        tags: vec![TAG_CUT; poly.len()],
    };
    let pieces = cut_along_line(&[ring], &[], u, axis, line, scratch)?;
    pieces.into_iter().filter(|p| p.side < 0).find_map(|p| {
        let mut points = p.rings.into_iter().next()?.points;
        let at = points.iter().position(|&q| q == first)?;
        points.rotate_left(at);
        Some(points)
    })
}
