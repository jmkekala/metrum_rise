// SPDX-License-Identifier: GPL-3.0-or-later

//! The audit of the building-rectangle test (`docs/parcels.md` section 13.2): every answer of
//! [`rect_fit`] and [`rect_any`] set against an answer worked out here by other means.
//!
//! The reference shares no code with `rect.rs`: it has its own frame, its own square root, its
//! own list of the searches section 6 names, and it decides a search differently. The kernel
//! sorts forbidden intervals and walks them; the reference tries the places where a leftmost
//! fit can only be (the start of the extent, and just past the right end of every edge part in
//! the band) and tests each by asking whether any polygon edge passes through the open
//! rectangle. Where the extent is small it also tries every whole place. A rectangle the
//! kernel returns is tested the same way in its own frame.

use super::check::frontage_flags;
use super::fixtures::{stored_results, test_block};
use super::generate::Rng;
use super::geom::is_simple;
use super::rect::{FoundRect, RectScratch, rect_any, rect_fit};
use super::types::{ParcelKind, Point};

// A point in a frame: (along, across).
type Frame = (i128, i128);

// The frame of section 6: `t = dot(u, x - a)`, `h = cross(u, x - a)`.
fn frame(polygon: &[Point], a: Point, u: Point) -> Vec<Frame> {
    polygon
        .iter()
        .map(|x| {
            let (dx, dy) = ((x[0] - a[0]) as i128, (x[1] - a[1]) as i128);
            let (ux, uy) = (u[0] as i128, u[1] as i128);
            (ux * dx + uy * dy, ux * dy - uy * dx)
        })
        .collect()
}

// The least whole `r` with `r^2 >= v`, by halving.
fn ceil_root(v: i128) -> i128 {
    let (mut lo, mut hi) = (0i128, 1i128 << 62);
    while lo < hi {
        let mid = (lo + hi) / 2;
        if mid * mid >= v {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    lo
}

fn shoelace(polygon: &[Point]) -> i128 {
    let n = polygon.len();
    (0..n)
        .map(|i| {
            let (p, q) = (polygon[i], polygon[(i + 1) % n]);
            p[0] as i128 * q[1] as i128 - p[1] as i128 * q[0] as i128
        })
        .sum()
}

// Compares the fractions `a.0 / a.1` and `b.0 / b.1` (positive denominators): is a < b?
fn less(a: (i128, i128), b: (i128, i128)) -> bool {
    a.0 * b.1 < b.0 * a.1
}

// Whether the segment from `p` to `r` has a point in the open box `(x0, x1) x (y0, y1)`.
//
// A point of the segment is `p + s (r - p)` with `s` in `[0, 1]`. Each coordinate that changes
// along the segment is strictly inside its range for `s` in an open interval; the segment
// passes through the box when the two intervals and `[0, 1]` have a common point: the greater
// lower end is under the lesser upper end, under 1, and the lesser upper end is over 0.
fn passes_through(p: Frame, r: Frame, x0: i128, x1: i128, y0: i128, y1: i128) -> bool {
    // (greatest lower end, least upper end), as fractions with positive denominators
    let mut ends: Option<((i128, i128), (i128, i128))> = None;
    for (c, d, c0, c1) in [(p.0, r.0 - p.0, x0, x1), (p.1, r.1 - p.1, y0, y1)] {
        if d == 0 {
            if !(c0 < c && c < c1) {
                return false;
            }
            continue;
        }
        // c + s d in (c0, c1)
        let (a, b) = if d > 0 {
            ((c0 - c, d), (c1 - c, d))
        } else {
            ((c - c1, -d), (c - c0, -d))
        };
        ends = Some(match ends {
            None => (a, b),
            Some((lo, hi)) => (
                if less(lo, a) { a } else { lo },
                if less(b, hi) { b } else { hi },
            ),
        });
    }
    ends.is_none_or(|(lo, hi)| less(lo, hi) && less(lo, (1, 1)) && less((0, 1), hi))
}

// Whether the point `c` (doubled frame coordinates) is inside the polygon `q`, by counting the
// edges a ray to the right crosses (even-odd).
fn inside_even_odd(q: &[Frame], c: Frame) -> bool {
    let n = q.len();
    let mut inside = false;
    for i in 0..n {
        let (a, b) = (
            (2 * q[i].0, 2 * q[i].1),
            (2 * q[(i + 1) % n].0, 2 * q[(i + 1) % n].1),
        );
        if (a.1 > c.1) == (b.1 > c.1) {
            continue;
        }
        // x of the edge at the ray's height against c.x: a.0 + (c.1 - a.1) (b.0 - a.0) / (b.1 - a.1)
        let (num, den) = ((c.1 - a.1) * (b.0 - a.0), b.1 - a.1);
        let right = if den > 0 {
            (c.0 - a.0) * den < num
        } else {
            (c.0 - a.0) * den > num
        };
        inside ^= right;
    }
    inside
}

// Whether the rectangle `t0 ..= t0 + wn` by `h0 ..= h0 + dn` lies in the polygon `q`: no edge
// passes through its open inside, and its centre is inside the polygon.
fn rectangle_inside(q: &[Frame], t0: i128, h0: i128, wn: i128, dn: i128) -> bool {
    let n = q.len();
    !(0..n).any(|i| passes_through(q[i], q[(i + 1) % n], t0, t0 + wn, h0, h0 + dn))
        && inside_even_odd(q, (2 * t0 + wn, 2 * h0 + dn))
}

// The least whole number at or above the fraction `num / den` (`den > 0`).
fn ceil_div(num: i128, den: i128) -> i128 {
    -((-num).div_euclid(den))
}

// One search of section 6 by the reference: is there a whole `t0` in `tlo ..= thi - wn` at
// which the rectangle at height `h0` lies in the polygon?
//
// A leftmost fit is at `tlo` or at the first whole place at or past the right end of an edge
// part that blocked the places before it; those ends are the greatest `t` of each edge's part
// in the closed band. With `every` set, every whole place is tried as well.
fn search(q: &[Frame], wn: i128, dn: i128, h0: i128, tlo: i128, thi: i128, every: bool) -> bool {
    let last = thi - wn;
    if last < tlo {
        return false;
    }
    let h1 = h0 + dn;
    let n = q.len();
    let mut places = vec![tlo];
    for i in 0..n {
        let (p, r) = (q[i], q[(i + 1) % n]);
        if p.1.max(r.1) < h0 || p.1.min(r.1) > h1 {
            continue;
        }
        // the edge's ends, each moved along the edge to the band's nearer line if outside it
        for (e, o) in [(p, r), (r, p)] {
            let hh = e.1.clamp(h0, h1);
            if hh == e.1 {
                places.push(e.0);
            } else {
                // t at height hh: e.0 + (hh - e.1) (o.0 - e.0) / (o.1 - e.1)
                let (mut num, mut den) = ((hh - e.1) * (o.0 - e.0), o.1 - e.1);
                if den < 0 {
                    num = -num;
                    den = -den;
                }
                places.push(e.0 + ceil_div(num, den));
            }
        }
    }
    let quick = places
        .iter()
        .any(|&t0| t0 >= tlo && t0 <= last && rectangle_inside(q, t0, h0, wn, dn));
    if every && last - tlo <= 4_096 {
        let slow = (tlo..=last).any(|t0| rectangle_inside(q, t0, h0, wn, dn));
        assert_eq!(quick, slow, "the reference's two searches differ");
    }
    quick
}

// The runs of consecutive frontage edges: (first vertex, edge count). A polygon that is
// frontage all round is one run from vertex 0.
fn runs(front: &[bool]) -> Vec<(usize, usize)> {
    let m = front.len();
    if front.iter().all(|&f| f) {
        return vec![(0, m)];
    }
    let mut out = Vec::new();
    for s in 0..m {
        if front[s] && !front[(s + m - 1) % m] {
            let len = (1..m).find(|&k| !front[(s + k) % m]).unwrap_or(m);
            out.push((s, len));
        }
    }
    out
}

fn parallel_same_way(a: Point, b: Point) -> bool {
    let (ax, ay, bx, by) = (a[0] as i128, a[1] as i128, b[0] as i128, b[1] as i128);
    ax * by - ay * bx == 0 && ax * bx + ay * by > 0
}

// Whether the edge at `ea` along `u` lies on the line of the edge tried before it and runs the
// same way.
fn same_line(prev: Option<(Point, Point)>, ea: Point, u: Point) -> bool {
    prev.is_some_and(|(pa, pu)| {
        let d = [ea[0] - pa[0], ea[1] - pa[1]];
        parallel_same_way(pu, u) && pu[0] as i128 * d[1] as i128 - pu[1] as i128 * d[0] as i128 == 0
    })
}

fn sizes(u: Point, w: i64, d: i64) -> (i128, i128, i128) {
    let l2 = u[0] as i128 * u[0] as i128 + u[1] as i128 * u[1] as i128;
    (
        l2,
        ceil_root(w as i128 * w as i128 * l2),
        ceil_root(d as i128 * d as i128 * l2),
    )
}

// Section 6, "at the street", by the reference.
fn reference_fit(polygon: &[Point], front: &[bool], w: i64, d: i64, every: bool) -> bool {
    let m = polygon.len();
    if m < 3 || shoelace(polygon) < 2 * w as i128 * d as i128 {
        return false;
    }
    for (s, len) in runs(front) {
        let a = polygon[s];
        let end = polygon[(s + len) % m];
        let chord = [end[0] - a[0], end[1] - a[1]];
        let extent = |q: &[Frame]| {
            let ts = (0..=len).map(|j| q[(s + j) % m].0);
            (ts.clone().min().unwrap_or(0), ts.max().unwrap_or(0))
        };
        if chord != [0, 0] {
            let (_, wn, dn) = sizes(chord, w, d);
            let q = frame(polygon, a, chord);
            let (tlo, thi) = extent(&q);
            let mut heights: Vec<i128> = (0..=len).map(|j| q[(s + j) % m].1).collect();
            heights.sort_unstable();
            heights.dedup();
            if heights
                .iter()
                .any(|&h0| search(&q, wn, dn, h0, tlo, thi, every))
            {
                return true;
            }
        }
        let mut prev = None;
        for j in 0..len {
            let (ea, eb) = (polygon[(s + j) % m], polygon[(s + j + 1) % m]);
            let u = [eb[0] - ea[0], eb[1] - ea[1]];
            if u == [0, 0] || (chord != [0, 0] && parallel_same_way(chord, u)) {
                continue;
            }
            if same_line(prev, ea, u) {
                continue;
            }
            prev = Some((ea, u));
            let (l2, wn, dn) = sizes(u, w, d);
            let q = frame(polygon, ea, u);
            let (tlo, thi) = extent(&q);
            let mut heights = vec![0i128];
            if l2 >= 5_000 * 5_000 {
                heights.extend((0..=len).map(|j| q[(s + j) % m].1).filter(|&h| h >= 0));
                heights.sort_unstable();
                heights.dedup();
            }
            if heights
                .iter()
                .any(|&h0| search(&q, wn, dn, h0, tlo, thi, every))
            {
                return true;
            }
        }
    }
    false
}

// Section 6, "at a dead end", by the reference.
fn reference_any(polygon: &[Point], w: i64, d: i64, every: bool) -> bool {
    let m = polygon.len();
    if m < 3 || shoelace(polygon) < 2 * w as i128 * d as i128 {
        return false;
    }
    let mut prev = None;
    for j in 0..m {
        let (ea, eb) = (polygon[j], polygon[(j + 1) % m]);
        let u = [eb[0] - ea[0], eb[1] - ea[1]];
        let (l2, wn, dn) = sizes(u, w, d);
        if l2 < 1_000 * 1_000 || same_line(prev, ea, u) {
            continue;
        }
        prev = Some((ea, u));
        let q = frame(polygon, ea, u);
        let tlo = q.iter().map(|x| x.0).min().unwrap_or(0);
        let thi = q.iter().map(|x| x.0).max().unwrap_or(0);
        if search(&q, wn, dn, 0, tlo, thi, every) {
            return true;
        }
    }
    false
}

// A rectangle the kernel returned: at least `w` by `d` and under a millimetre more, inside the
// polygon by the reference's test, on or above its frame's line.
fn found_is_sound(polygon: &[Point], found: &FoundRect, w: i64, d: i64) -> bool {
    let (l2, wn, dn) = sizes(found.dir, w, d);
    l2 > 0
        && (found.width, found.depth) == (wn, dn)
        && wn * wn >= w as i128 * w as i128 * l2
        && (wn - 1) * (wn - 1) < w as i128 * w as i128 * l2
        && dn * dn >= d as i128 * d as i128 * l2
        && (dn - 1) * (dn - 1) < d as i128 * d as i128 * l2
        && rectangle_inside(
            &frame(polygon, found.anchor, found.dir),
            found.along,
            found.across,
            wn,
            dn,
        )
}

/// Counts of an audit run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct AuditCounts {
    // polygons drawn, and those that were simple and counter-clockwise and so were judged
    drawn: u64,
    judged: u64,
    // answers at the street: fits, and does not fit
    street_fits: u64,
    street_fails: u64,
    // answers at a dead end
    any_fits: u64,
    any_fails: u64,
    // answers that differ from the reference, and returned rectangles that are not sound
    disagree: u64,
    unsound: u64,
}

// Judges one polygon with one rectangle, both ways.
fn judge(
    polygon: &[Point],
    front: &[bool],
    w: i64,
    d: i64,
    every: bool,
    scratch: &mut RectScratch,
    c: &mut AuditCounts,
) {
    let got = rect_fit(polygon, front, w, d, scratch);
    let want = reference_fit(polygon, front, w, d, every);
    c.disagree += (got.is_some() != want) as u64;
    if let Some(r) = got {
        c.street_fits += 1;
        c.unsound += !found_is_sound(polygon, &r, w, d) as u64;
    } else {
        c.street_fails += 1;
    }
    let got = rect_any(polygon, w, d, scratch);
    let want = reference_any(polygon, w, d, every);
    c.disagree += (got.is_some() != want) as u64;
    if let Some(r) = got {
        c.any_fits += 1;
        c.unsound += !found_is_sound(polygon, &r, w, d) as u64;
    } else {
        c.any_fails += 1;
    }
}

// A polygon of 3 to 9 lattice points with coordinates of 0 to `g` units: random points, in
// drawn order or ordered round their centre.
fn lattice_polygon(r: &mut Rng, g: u64, unit: i64) -> Vec<Point> {
    let n = 3 + r.below(7) as usize;
    let mut p: Vec<Point> = (0..n)
        .map(|_| [r.below(g + 1) as i64, r.below(g + 1) as i64])
        .collect();
    if r.below(4) != 0 {
        let (cx, cy) = p.iter().fold((0, 0), |s, q| {
            (s.0 + q[0] * n as i64, s.1 + q[1] * n as i64)
        });
        // sort by half plane, then by turn, about the centre (scaled by n to stay whole)
        let key = |q: &Point| {
            (
                q[0] * n as i64 * n as i64 - cx,
                q[1] * n as i64 * n as i64 - cy,
            )
        };
        p.sort_by(|a, b| {
            let (a, b) = (key(a), key(b));
            let half = |v: (i64, i64)| (v.1 < 0 || (v.1 == 0 && v.0 < 0)) as u8;
            half(a)
                .cmp(&half(b))
                .then((b.0 as i128 * a.1 as i128).cmp(&(a.0 as i128 * b.1 as i128)))
        });
    }
    for q in p.iter_mut() {
        *q = [q[0] * unit, q[1] * unit];
    }
    p
}

// One generated case: a lattice polygon, some of its edges marked as frontage, and three
// rectangles. `unit` is the lattice step in millimetres; at a step over 1 some vertices are
// moved by a millimetre or two, so that frames are not all on lattice lines.
fn generated_case(r: &mut Rng, unit: i64, scratch: &mut RectScratch, c: &mut AuditCounts) {
    let g = if unit == 1 { 10 } else { 20 };
    let mut polygon = lattice_polygon(r, g, unit);
    if unit > 1 {
        for q in polygon.iter_mut() {
            if r.below(4) == 0 {
                *q = [q[0] + r.below(5) as i64 - 2, q[1] + r.below(5) as i64 - 2];
            }
        }
    }
    c.drawn += 1;
    if !is_simple(&polygon) {
        return;
    }
    if shoelace(&polygon) < 0 {
        polygon.reverse();
    }
    if shoelace(&polygon) == 0 {
        return;
    }
    c.judged += 1;
    let m = polygon.len();
    let all = r.below(10) == 0;
    let front: Vec<bool> = (0..m).map(|_| all || r.below(5) < 2).collect();
    for _ in 0..3 {
        // On the 1 mm lattice a rectangle is at least two frame units wide. One unit wide, two
        // neighbouring places share no inside and a search could pass between them; section 6
        // does not claim that case (a frame unit is under a millimetre, a width is metres).
        let (w, d) = if unit == 1 {
            (2 + r.below(5) as i64, 2 + r.below(5) as i64)
        } else {
            (
                2 * unit + r.below(8 * unit as u64) as i64,
                2 * unit + r.below(8 * unit as u64) as i64,
            )
        };
        judge(&polygon, &front, w, d, unit == 1, scratch, c);
    }
}

// The generated families: `tiny` cases on a lattice of 1 mm (every whole place of a search is
// tried by the reference too), and `metre` cases on a lattice of 400 mm with coordinates up to
// 8 m, where edges under 1 m and of 5 m or more both come up.
fn audit(seed: u64, tiny: u64, metre: u64) -> AuditCounts {
    let mut c = AuditCounts::default();
    let mut scratch = RectScratch::default();
    for case in 0..tiny {
        generated_case(&mut Rng::for_case(seed, case), 1, &mut scratch, &mut c);
    }
    for case in 0..metre {
        generated_case(
            &mut Rng::for_case(seed + 1, case),
            400,
            &mut scratch,
            &mut c,
        );
    }
    c
}

#[test]
fn the_rectangle_test_agrees_with_the_reference_on_generated_polygons() {
    let c = audit(51, 6_000, 6_000);
    assert_eq!((c.disagree, c.unsound), (0, 0), "{c:?}");
    // both answers are common in both tests
    assert!(c.judged > 6_000, "{c:?}");
    assert!(c.street_fits > 1_500 && c.street_fails > 5_000, "{c:?}");
    assert!(c.any_fits > 3_000 && c.any_fails > 5_000, "{c:?}");
}

/// The full audit: 200,000 tiny and 200,000 metre cases, seeds 53 and 54. Recorded 2026-12-05
/// in `docs/parcels.md` section 13.2.
#[test]
#[ignore = "long sweep; run by hand when the rectangle test changes"]
fn rectangle_audit_full() {
    let c = audit(53, 200_000, 200_000);
    assert_eq!((c.disagree, c.unsound), (0, 0), "{c:?}");
    assert_eq!(c, RECTANGLE_AUDIT_FULL, "{c:?}");
}

/// The full audit's counts, as recorded.
const RECTANGLE_AUDIT_FULL: AuditCounts = AuditCounts {
    drawn: 400_000,
    judged: 303_507,
    street_fits: 327_442,
    street_fails: 583_079,
    any_fits: 272_628,
    any_fails: 637_893,
    disagree: 0,
    unsound: 0,
};

#[test]
fn every_stored_prototype_parcel_holds_its_profiles_rectangle() {
    let mut scratch = RectScratch::default();
    let mut flags = Vec::new();
    let mut c = AuditCounts::default();
    let (mut parcels, mut held) = (0, 0);
    for result in stored_results() {
        let block = test_block(&result.block).block().expect("a valid block");
        let profile = result.profile.profile();
        for p in &result.parcels {
            parcels += 1;
            let (w, d) = (profile.rect_width, profile.rect_depth);
            frontage_flags(&block, &p.polygon, &mut flags);
            let found = if p.kind == ParcelKind::DeadEnd {
                rect_any(&p.polygon, w, d, &mut scratch)
            } else {
                rect_fit(&p.polygon, &flags, w, d, &mut scratch)
            };
            held += found.is_some_and(|r| found_is_sound(&p.polygon, &r, w, d)) as u32;
            // the same parcel against the reference, with its own rectangle and with larger
            // ones that fit in fewer and fewer parcels
            for (num, den) in [(1, 1), (3, 2), (2, 1), (3, 1)] {
                c.judged += 1;
                judge(
                    &p.polygon,
                    &flags,
                    w * num / den,
                    d * num / den,
                    false,
                    &mut scratch,
                    &mut c,
                );
            }
        }
    }
    assert_eq!((parcels, held), (618, 618));
    assert_eq!((c.disagree, c.unsound), (0, 0), "{c:?}");
    // both answers often enough to be worth comparing (on the houses' cut of round P7b, 771
    // fits and 1,701 fails at the street; 800 each before, on 669 stored parcels)
    assert!(c.street_fits > 750 && c.street_fails > 750, "{c:?}");
}
