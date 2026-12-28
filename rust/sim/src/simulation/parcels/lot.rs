// SPDX-License-Identifier: GPL-3.0-or-later

//! A parcel cut at a landing (`PARCEL-28`, `docs/parcels.md` section 20.28, widened to every
//! class by round UN3 of `PARCEL-42`, section 20.33): the lot a building takes of the free parcel
//! it lands on, and the rest left free.
//!
//! [`landing_lot`] is rules 2 to 4 of section 20.28, a pure function of the free parcel's
//! polygon and street flags, its block (for the flags of the pieces), the land use's profile
//! and the building's recipe rectangle. Growth's scan, the execution of a queued spawn and the
//! entrance preview call it, so they find the same lot. Rule 1 (which landings it applies to)
//! is the caller's; rule 6 (the kernel's trial) is the book's, which compares its cut against
//! the rest found here ([`rest_in_parcels`]).
//!
//! Integers only. Everything is written into the caller's [`LotScratch`]; nothing is allocated
//! once its buffers have grown (the clip writes its two pieces into the scratch too,
//! `cut_in_two`, the box split's own cut of section 8.4).

use super::blocks::TAKE_OUT_SEAM_MM;
use super::box_split::cut::{CutHalf, CutScratch, Ring, TAG_CUT, cut_in_two};
use super::check::{frontage_flags, frontage_length, road_edge_flags};
use super::geom::{cross, dot, isqrt, len2, sub, twice_area};
use super::place::side_frontage;
use super::rect::{FoundRect, RectScratch, rect_fit, rect_fit_room, rect_fit_room_longest};
use super::types::{Block, Parcel, Point, Profile};

// The square of the tangent of 10 degrees in millionths (round S2's measure of "square").
const SQUARE_TAN2_MILLIONTHS: i128 = 31_091;

/// Why a landing takes the whole parcel (rules 2 to 4 of section 20.28): the reason at the end
/// tried first (the corner end of a corner parcel, else the low end).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LotRefusal {
    /// The cut rectangle fits nowhere at the frontage, or the rest's extent along the frame is
    /// under the profile's width.
    NoRoom,
    /// The line does not cut the parcel into exactly two pieces of one ring each.
    NotTwoPieces,
    /// The line meets no street edge, or a street edge it meets runs off the frame by more
    /// than 10 degrees.
    NotSquare,
    /// The rest fails the kernel's test of a parcel: frontage under the profile's width, or no
    /// profile rectangle at its frontage.
    RestNoParcel,
    /// The lot fails the same test.
    LotNoParcel,
    /// The building's recipe rectangle fits nowhere at the lot's frontage.
    BuildingOff,
}

/// A strips' group a landing may cut a lot of (`PARCEL-86`, `docs/parcels.md` section 20.34):
/// its street side and the free parcels its rest may go to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GroupEnds {
    /// The side the group fronts on, as an index into the sides of the block its cut was given.
    pub side: u32,
    /// The places among the block's parcels of the free parcels beside the group on its street:
    /// the one its frontage follows and the one that follows it; `None` where none is free.
    pub beside: [Option<u32>; 2],
}

/// What [`landing_lot`] reuses, and where it writes the lot it finds.
#[derive(Clone, Debug, Default)]
pub struct LotScratch {
    rect: RectScratch,
    cut: CutScratch,
    ring: Ring,
    // the clip's two pieces, in the order its walk finds them
    halves: [CutHalf; 2],
    flags: Vec<bool>,
    // the parcel's edges on the road's edge (street and curb returns): where its corner lies
    road: Vec<bool>,
    /// The lot: counter-clockwise from its smallest vertex, in the parcel's frame.
    pub lot: Vec<Point>,
    /// Per edge of [`Self::lot`], whether it is street frontage of the block.
    pub lot_front: Vec<bool>,
    /// The rest left free, counter-clockwise from its smallest vertex.
    pub rest: Vec<Point>,
    /// The free parcel the rest goes to ([`group_lot`]): its place among the block's parcels.
    /// `None` for a rest that is a parcel of its own.
    pub beside: Option<u32>,
}

/// The lot of a landing on the free parcel `polygon` (its street flags `front` against the
/// block `whole`, as `check::frontage_flags` gives them) for a building whose recipe rectangle
/// is `need` (`W_R x D_R`, millimetres) on land cut with `profile` (rules 2 to 4 of section
/// 20.28):
///
/// 1. The cut rectangle `C = max(W_R, W_p) x max(D_R, D_p)` is fitted on the whole parcel by the
///    placement's own fit ([`rect_fit_room`]): its frame, first start and last start.
/// 2. At the low end `C` stands at its first start and the cut line runs square to the frame
///    2 mm beyond its far side; at the high end `C` stands at the room's last start and the
///    line runs 2 mm before its near side. The first end whose tests pass is taken: the corner
///    end first on a corner parcel ([`corner_is_high`]), else the low end first.
/// 3. The tests at an end, in order: the rest's extent along the frame is at least `W_p`; the
///    box split's own clip cuts the parcel into exactly two pieces of one ring each; the line
///    meets a street edge and every street edge it meets runs with the frame within 10
///    degrees; the rest and the lot each pass the kernel's test of a parcel (frontage at least
///    `W_p`, the profile's rectangle fits at it); the building's rectangle fits at the lot's
///    frontage.
///
/// Before any fit the exact early test [`lot_out_of_reach`] refuses (`NoRoom`) a parcel no frame
/// of which is as long as `C` and the rest's `W_p` together: it refuses only what the fit and
/// the rest's room would refuse.
///
/// `Ok(high)` (the end taken) with the lot, its flags and the rest in `s`; else the reason at the
/// end tried first. Bound: the early test's `O(f n)`; past it one rectangle fit on the parcel,
/// the road flags `O(n s)` for the block's `s` road edges, and per end tried one clip
/// `O(n log n + n^2)` (the clip's simple-polygon test) and three rectangle fits on pieces of
/// `O(n)` vertices; no allocation once `s` has grown.
pub fn landing_lot(
    whole: &Block,
    polygon: &[Point],
    front: &[bool],
    profile: &Profile,
    need: (i64, i64),
    s: &mut LotScratch,
) -> Result<bool, LotRefusal> {
    group_lot(whole, polygon, front, profile, need, None, s)
}

/// [`landing_lot`] on a strips' group with `ends` (`docs/parcels.md` section 20.34, the rest of a
/// group): an end whose rest has less street than the profile's width, so is no parcel of its
/// own, passes too where a free parcel stands beside the group on the rest's side. The rest is
/// that parcel's then ([`LotScratch::beside`]): section 9.1, step 3 gives the parcel up beside
/// the lot and the block's next cut lays both again. The lot's street flags are its edges on
/// the group's side, as the group's are. With `ends` `None` it is [`landing_lot`]. Its bound.
pub fn group_lot(
    whole: &Block,
    polygon: &[Point],
    front: &[bool],
    profile: &Profile,
    need: (i64, i64),
    ends: Option<&GroupEnds>,
    s: &mut LotScratch,
) -> Result<bool, LotRefusal> {
    if lot_out_of_reach(polygon, front, lot_reach(profile, need.0, ends)) {
        return Err(LotRefusal::NoRoom);
    }
    lot_by_fit(whole, polygon, front, profile, need, ends, s)
}

/// The least length along its street of land a lot for a need `need_width` wide is cut of: the
/// cut rectangle's width and the profile's for the rest, or the rectangle's alone where a parcel
/// beside the land takes the rest. `O(1)`.
pub fn lot_reach(profile: &Profile, need_width: i64, ends: Option<&GroupEnds>) -> i64 {
    let w = profile.rect_width;
    let taken = ends.is_some_and(|e| e.beside.iter().any(Option::is_some));
    need_width.max(w) + if taken { 0 } else { w }
}

// [`landing_lot`] past its early test: rules 2 to 4 from the cut rectangle's fit on. The tests
// compare it with [`landing_lot`] on every parcel of the record sets (the early test is exact).
#[cfg(any(test, feature = "test-support"))]
pub fn landing_lot_by_fit(
    whole: &Block,
    polygon: &[Point],
    front: &[bool],
    profile: &Profile,
    need: (i64, i64),
    s: &mut LotScratch,
) -> Result<bool, LotRefusal> {
    lot_by_fit(whole, polygon, front, profile, need, None, s)
}

// [`group_lot`] past its early test.
fn lot_by_fit(
    whole: &Block,
    polygon: &[Point],
    front: &[bool],
    profile: &Profile,
    need: (i64, i64),
    ends: Option<&GroupEnds>,
    s: &mut LotScratch,
) -> Result<bool, LotRefusal> {
    s.beside = None;
    let (w, d) = (profile.rect_width, profile.rect_depth);
    let (cw, cd) = (need.0.max(w), need.1.max(d));
    let (found, room) =
        rect_fit_room_longest(polygon, front, cw, cd, &mut s.rect).ok_or(LotRefusal::NoRoom)?;
    s.ring.points.clear();
    s.ring.points.extend_from_slice(polygon);
    s.ring.tags.clear();
    s.ring.tags.resize(polygon.len(), TAG_CUT);
    road_edge_flags(whole, polygon, &mut s.road);
    let order = if corner_is_high(polygon, front, &s.road, found.dir) {
        [true, false]
    } else {
        [false, true]
    };
    let mut first = None;
    for high in order {
        match lot_at_end(whole, polygon, front, &found, room, profile, need, ends, high, s) {
            Ok(()) => return Ok(high),
            Err(why) => first = first.or(Some(why)),
        }
    }
    Err(first.unwrap_or(LotRefusal::NoRoom))
}

/// The early test of `docs/parcels.md` 20.33 point 10 (round UN3): whether no frame the cut
/// rectangle's fit may search on `polygon` (each frontage run's chord and each frontage edge, by
/// `front`) has the polygon `reach` millimetres long or more along it, `reach` being the cut
/// rectangle's width and the profile's together. Exact: a lot at either end needs the polygon's
/// extent along the fit's frame to hold the rectangle (its width rounded up in frame units) and
/// the rest's room of at least `W_p` beside it, so where this is `true` the fit or the room test
/// refuses too (`NoRoom`). The fit searches a subset of these frames, so the test is weaker than
/// the fit, never stronger. `O(f n)` for the polygon's `n` vertices and `f` frontage edges and
/// runs, integers only, no allocation.
pub fn lot_out_of_reach(polygon: &[Point], front: &[bool], reach: i64) -> bool {
    let n = polygon.len();
    if n < 3 || front.len() != n {
        return true;
    }
    let reach2 = reach as i128 * reach as i128;
    // the polygon's extent along `u` is under `reach`: `ext^2 < reach^2 |u|^2` in frame units
    let short = |u: Point| {
        let l2 = len2(u);
        if l2 == 0 {
            return true;
        }
        let (lo, hi) = (polygon.iter()).fold((i128::MAX, i128::MIN), |(lo, hi), &p| {
            (lo.min(dot(u, p)), hi.max(dot(u, p)))
        });
        (hi - lo) * (hi - lo) < reach2 * l2
    };
    let all = front.iter().all(|&f| f);
    for i in (0..n).filter(|&i| front[i]) {
        if !short(sub(polygon[(i + 1) % n], polygon[i])) {
            return false;
        }
        // a run starts here: its chord, to the end of the run
        if !all && !front[(i + n - 1) % n] {
            let mut j = i;
            while front[j % n] && j < i + n {
                j += 1;
            }
            if !short(sub(polygon[j % n], polygon[i])) {
                return false;
            }
        }
    }
    true
}

/// Whether the corner of a corner parcel lies at the high end of the frame `u` the cut
/// rectangle was found in (20.33 point 3, round UN3: a corner parcel's lot stands at the corner).
/// The corner is the parcel's road edges (`road`: street and curb returns) that are not frontage
/// running with the frame within 10 degrees: curb returns and the other street. `true` when
/// there are such edges and all their ends lie beyond the middle of the parcel's extent along
/// `u`; else the low end is tried first, as for any parcel. `O(n)`.
pub fn corner_is_high(polygon: &[Point], front: &[bool], road: &[bool], u: Point) -> bool {
    let n = polygon.len();
    if road.len() != n || front.len() != n {
        return false;
    }
    let (lo, hi) = (polygon.iter()).fold((i128::MAX, i128::MIN), |(lo, hi), &p| {
        (lo.min(dot(u, p)), hi.max(dot(u, p)))
    });
    let mut any = false;
    for i in (0..n).filter(|&i| road[i]) {
        let e = sub(polygon[(i + 1) % n], polygon[i]);
        if front[i] && runs_with(u, e) {
            continue;
        }
        // both ends beyond the middle: `2 t > lo + hi`
        for p in [polygon[i], polygon[(i + 1) % n]] {
            if 2 * dot(u, p) <= lo + hi {
                return false;
            }
        }
        any = true;
    }
    any
}

/// Whether `e` runs the way of `u` within 10 degrees (round S2's measure of "square"). `O(1)`.
pub(super) fn runs_with(u: Point, e: Point) -> bool {
    let (c, k) = (cross(u, e), dot(u, e));
    k > 0 && c * c * 1_000_000 <= SQUARE_TAN2_MILLIONTHS * k * k
}

// The tests of one end (rule 4); on success the lot, its flags, the rest and the parcel it goes
// to are in `s`.
#[allow(clippy::too_many_arguments)]
fn lot_at_end(
    whole: &Block,
    polygon: &[Point],
    front: &[bool],
    found: &FoundRect,
    room: i128,
    profile: &Profile,
    need: (i64, i64),
    ends: Option<&GroupEnds>,
    high: bool,
    s: &mut LotScratch,
) -> Result<(), LotRefusal> {
    let (w, d) = (profile.rect_width, profile.rect_depth);
    let u = found.dir;
    let l2 = len2(u);
    // one millimetre in frame units, rounded up
    let unit = isqrt(l2 as u128) as i128 + 1;
    let base = dot(u, found.anchor);
    let t = |p: Point| dot(u, p) - base;
    let (tmin, tmax) = (polygon.iter()).fold((i128::MAX, i128::MIN), |(lo, hi), &p| {
        (lo.min(t(p)), hi.max(t(p)))
    });
    // the line, and the rest's extent along the frame beyond it
    let (line, left) = if high {
        (room - 2 * unit, room - tmin)
    } else {
        (
            found.along + found.width + 2 * unit,
            tmax - found.along - found.width,
        )
    };
    // the free parcel beside the group on the rest's side of the lot, with the group's side
    let next = ends.and_then(|e| Some((e.beside[usize::from(!high)]?, e.side)));
    let narrow = left * left < w as i128 * w as i128 * l2;
    if left <= 0 || (narrow && next.is_none()) {
        return Err(LotRefusal::NoRoom);
    }
    let ring = std::slice::from_ref(&s.ring);
    if !cut_in_two(ring, &[], u, 0, line + base, &mut s.cut, &mut s.halves) {
        return Err(LotRefusal::NotTwoPieces);
    }
    // the street edges the line meets run with the frame within 10 degrees
    let n = polygon.len();
    let mut met = false;
    for i in (0..n).filter(|&i| front[i]) {
        let (a, b) = (t(polygon[i]) - line, t(polygon[(i + 1) % n]) - line);
        if a.min(b) <= 0 && a.max(b) >= 0 {
            let e = sub(polygon[(i + 1) % n], polygon[i]);
            let (c, d) = (cross(u, e), dot(u, e));
            if c * c * 1_000_000 > SQUARE_TAN2_MILLIONTHS * d * d {
                return Err(LotRefusal::NotSquare);
            }
            met = true;
        }
    }
    if !met {
        return Err(LotRefusal::NotSquare);
    }
    // the lot holds the rectangle: the line's negative side at the low end, positive at the high
    let side = if high { 1 } else { -1 };
    let lot = s.halves.iter().position(|h| h.side == side);
    let rest = s.halves.iter().position(|h| h.side == -side);
    let (Some(lot), Some(rest)) = (lot, rest) else {
        return Err(LotRefusal::NotTwoPieces);
    };
    from_smallest(&s.halves[rest].ring.points, &mut s.rest);
    frontage_flags(whole, &s.rest, &mut s.flags);
    let mut beside = None;
    if narrow
        || frontage_length(&s.rest, &s.flags) < w
        || rect_fit(&s.rest, &s.flags, w, d, &mut s.rect).is_none()
    {
        // no parcel of its own: the parcel beside takes it where 9.1, step 3 gives that one up,
        // for more than 2 mm and less than the profile's width of the side's street
        let (next, side) = next.ok_or(LotRefusal::RestNoParcel)?;
        side_frontage(whole, &s.rest, side, &mut s.flags);
        let street = frontage_length(&s.rest, &s.flags);
        if street <= 2 || street >= w {
            return Err(LotRefusal::RestNoParcel);
        }
        beside = Some(next);
    }
    // a lot is a parcel by the kernel's test too: it stands when it is freed alone
    from_smallest(&s.halves[lot].ring.points, &mut s.lot);
    frontage_flags(whole, &s.lot, &mut s.lot_front);
    if frontage_length(&s.lot, &s.lot_front) < w
        || rect_fit(&s.lot, &s.lot_front, w, d, &mut s.rect).is_none()
    {
        return Err(LotRefusal::LotNoParcel);
    }
    if let Some(ends) = ends {
        side_frontage(whole, &s.lot, ends.side, &mut s.lot_front);
    }
    if rect_fit_room(&s.lot, &s.lot_front, need.0, need.1, &mut s.rect).is_none() {
        return Err(LotRefusal::BuildingOff);
    }
    s.beside = beside;
    Ok(())
}

#[cfg(any(test, feature = "test-support"))]
impl LotScratch {
    // Every buffer's address and capacity, the clip's and the fits' included: a pass of the lot
    // function that changes none of them allocated nothing.
    pub fn buffer_marks(&self) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        self.rect.buffer_marks(&mut out);
        self.cut.buffer_marks(&mut out);
        let rings = [&self.ring, &self.halves[0].ring, &self.halves[1].ring];
        for r in rings {
            out.push((r.points.as_ptr() as usize, r.points.capacity()));
            out.push((r.tags.as_ptr() as usize, r.tags.capacity()));
        }
        out.push((self.flags.as_ptr() as usize, self.flags.capacity()));
        out.push((self.road.as_ptr() as usize, self.road.capacity()));
        out.push((self.lot_front.as_ptr() as usize, self.lot_front.capacity()));
        for v in [&self.lot, &self.rest] {
            out.push((v.as_ptr() as usize, v.capacity()));
        }
        out
    }
}

// `points` into `out`, turned to start at its smallest vertex (x, then y), as a built parcel's
// record keeps it. `O(n)`, no allocation once `out` has grown.
fn from_smallest(points: &[Point], out: &mut Vec<Point>) {
    let m = (0..points.len()).min_by_key(|&i| points[i]).unwrap_or(0);
    out.clear();
    out.extend_from_slice(&points[m..]);
    out.extend_from_slice(&points[..m]);
}

// `TAKE_OUT_SEAM_MM x sqrt 2` rounded up: the farthest a point of the take-out's seam (the lot
// widened by the seam on each axis) lies from the lot's outline, so from the rest's (the lot and
// the rest share no inner point). The assertions fail the build when the seam changes.
const SEAM_DIAGONAL_MM: i64 = 8;
const _: () =
    assert!(SEAM_DIAGONAL_MM * SEAM_DIAGONAL_MM >= 2 * TAKE_OUT_SEAM_MM * TAKE_OUT_SEAM_MM);
const _: () = assert!(
    (SEAM_DIAGONAL_MM - 1) * (SEAM_DIAGONAL_MM - 1) < 2 * TAKE_OUT_SEAM_MM * TAKE_OUT_SEAM_MM
);

/// How far along the rest's outline rule 6 lets its land move (`PARCEL-45`): 1 mm for the
/// clip's rounding of its crossings to the lattice, and the take-out's seam, which a later cut
/// that takes the lot out of an earlier cut's built parcel cuts off the rest.
pub const REST_REACH_MM: i128 = 1 + SEAM_DIAGONAL_MM as i128;

/// Whether the new free parcels of a block cut with a lot built, of twice the area `new_area`
/// together, hold the rest `rest` that [`landing_lot`] found (rule 6 of section 20.28): some
/// land, and twice their area within twice the rest's perimeter times 9 mm of twice the rest's.
/// The 9 mm are 1 mm for the clip of the region step, which rounds its crossings to the lattice
/// (each edge's length is rounded up too), and 8 mm for the take-out's seam
/// (`TAKE_OUT_SEAM_MM` on each axis, so within `TAKE_OUT_SEAM_MM x sqrt 2` of the rest's
/// outline), which a later cut leaves off the rest when it takes the lot out of an earlier
/// cut's built parcel (`PARCEL-45`); the points of a polygon within `d` of its outline have an
/// area of at most `d` times its perimeter. `O(n)`.
pub fn rest_in_parcels(rest: &[Point], new_area: i128) -> bool {
    rings_in_parcels(&[rest], new_area)
}

// [`rest_in_parcels`] for the land of several rings that share no area.
fn rings_in_parcels(rings: &[&[Point]], new_area: i128) -> bool {
    let want: i128 = rings.iter().map(|r| twice_area(r)).sum();
    let reach: i128 = rings.iter().map(|r| perimeter(r)).sum();
    new_area > 0 && (new_area - want).abs() <= 2 * reach * REST_REACH_MM
}

// The perimeter of the ring `ring` in millimetres, each edge's length rounded up. `O(n)`.
fn perimeter(ring: &[Point]) -> i128 {
    let m = ring.len();
    (0..m)
        .map(|j| isqrt(len2(sub(ring[(j + 1) % m], ring[j])) as u128) as i128 + 1)
        .sum()
}

/// Rule 6's kept land (`PARCEL-77`, option T): whether the new free parcels of a block cut a
/// second time with the kept leaf `leaf` built, of twice the area `new_area` together, hold the
/// land of the joined plot `plot` (its free parcels' polygons before) outside the leaf: twice
/// their area within twice the perimeters of the plot's parcels and the leaf times 9 mm of
/// twice the plot's area less the leaf's, as [`rest_in_parcels`] reads a rest (that land's
/// outline lies on those rings). `O(n)` over the rings' vertices.
pub fn kept_rest_in_parcels(plot: &[&[Point]], leaf: &[Point], new_area: i128) -> bool {
    let want = plot.iter().map(|p| twice_area(p)).sum::<i128>() - twice_area(leaf);
    let reach = plot.iter().map(|p| perimeter(p)).sum::<i128>() + perimeter(leaf);
    (new_area - want).abs() <= 2 * reach * REST_REACH_MM
}

/// Whether every vertex of `polygon` lies inside or on the ring `ring`, or nearer to its
/// outline than the 9 mm a rest is read within ([`rest_in_parcels`]: the clip's lattice and the
/// take-out's seam): the leaf of a cut that holds a lot (`PARCEL-77`, the kept land), whose
/// lines and the lot's are rounded to the lattice apart. `O(n m)`.
pub fn holds_within_reach(ring: &[Point], polygon: &[Point]) -> bool {
    use super::geom::{Place, point_in_polygon};
    (polygon.iter()).all(|&q| {
        point_in_polygon(ring, q) != Place::Outside || near_outline(ring, q, REST_REACH_MM as i64)
    })
}

/// Whether the point `q` lies nearer than `width` millimetres to the outline of the ring
/// `ring` (`PARCEL-77`: a kept leaf is less than a profile's width wider than its lot). Exact in
/// integers. `O(n)`.
pub fn near_outline(ring: &[Point], q: Point, width: i64) -> bool {
    let w2 = width as i128 * width as i128;
    let n = ring.len();
    (0..n).any(|j| {
        let (a, b) = (ring[j], ring[(j + 1) % n]);
        let (d, qa) = (sub(b, a), sub(q, a));
        let (t, l2) = (dot(qa, d), len2(d));
        if t <= 0 || l2 == 0 {
            len2(qa) < w2
        } else if t >= l2 {
            len2(sub(q, b)) < w2
        } else {
            let c = cross(d, qa);
            c * c < w2 * l2
        }
    })
}

/// Rule 6 of section 20.28, the kernel's trial: whether the cut of a block with a lot built
/// (`after`, its free parcels) stands against the cut before (`before`, its free parcels, of
/// which the lot was cut from the one at place `cut`): every other free parcel of `before` is a
/// free parcel of `after` to the bit, and the free parcels of `after` that were not in `before`
/// hold the rest `rest` ([`rest_in_parcels`]: within 9 mm along its outline, the clip's 1 mm
/// and the take-out's seam). [`plot_cut_stands`] for a plot of one parcel. `O((F + G) log F)`
/// for the `F` and `G` free parcels, one sorted list of references.
pub fn lot_cut_stands(before: &[Parcel], cut: usize, after: &[Parcel], rest: &[Point]) -> bool {
    plot_cut_stands(before, &[cut as u32], after, rest)
}

/// [`lot_cut_stands`] for a lot cut of the plot of the free parcels at the places `plot` of
/// `before` (ascending): one parcel, or a joined plot of the box split (`PARCEL-77`, rule 6 as
/// amended: "every other free parcel" is every free parcel outside the plot). `O((F + G) log F
/// + F log k)` for the plot's `k` parcels.
pub fn plot_cut_stands(before: &[Parcel], plot: &[u32], after: &[Parcel], rest: &[Point]) -> bool {
    plot_kept_outside(before, plot, after).is_some_and(|area| rest_in_parcels(rest, area))
}

/// [`plot_cut_stands`] for a lot of a strips' group whose rest goes to the free parcel at the
/// place `beside` of `before` ([`group_lot`]): that parcel may change too, and the new free
/// parcels hold its land and the rest's together. The bound of [`plot_cut_stands`].
pub fn beside_cut_stands(
    before: &[Parcel],
    (plot, beside): (&[u32], u32),
    after: &[Parcel],
    rest: &[Point],
) -> bool {
    let Some(next) = before.get(beside as usize) else {
        return false;
    };
    let mut moved = plot.to_vec();
    moved.push(beside);
    moved.sort_unstable();
    plot_kept_outside(before, &moved, after)
        .is_some_and(|area| rings_in_parcels(&[rest, &next.polygon], area))
}

/// The first half of [`plot_cut_stands`]: when every free parcel of `before` outside the plot
/// at the places `plot` (ascending) is a free parcel of `after` to the bit, twice the area of
/// the free parcels of `after` that were not in `before` together; else `None`.
/// `O((F + G) log F + F log k)`.
pub fn plot_kept_outside(before: &[Parcel], plot: &[u32], after: &[Parcel]) -> Option<i128> {
    let mut old: Vec<&[Point]> = (before.iter().enumerate())
        .filter(|&(j, _)| plot.binary_search(&(j as u32)).is_err())
        .map(|(_, p)| p.polygon.as_slice())
        .collect();
    old.sort_unstable();
    let mut new: Vec<&[Point]> = after.iter().map(|p| p.polygon.as_slice()).collect();
    new.sort_unstable();
    if old.iter().any(|p| new.binary_search(p).is_err()) {
        return None;
    }
    let area: i128 = (new.iter())
        .filter(|p| old.binary_search(p).is_err())
        .map(|p| twice_area(p))
        .sum();
    Some(area)
}

#[cfg(test)]
mod tests;
