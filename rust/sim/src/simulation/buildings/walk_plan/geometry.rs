// SPDX-License-Identifier: GPL-3.0-or-later

//! The walk plan's free area (`PARK-40`): the paving's union less the walls' union shrunk by
//! [`WALL_INSET_M`], through the overlay crate the lot check uses (`i_overlay`), and the tests
//! the derivation asks of it: inside, visibility, the door link and the portals. A point within
//! [`PAVING_SLACK_M`] of the free area counts as inside. Every test is O(E) for E free-area
//! edges (visibility O(E log E)); authoring and registry load only.

use super::{DOOR_LINK_REACH_M, MIN_PORTAL_M, PAVING_SLACK_M, WALL_INSET_M, WalkStreet};
use i_overlay::core::{fill_rule::FillRule, overlay_rule::OverlayRule};
use i_overlay::float::single::SingleFloatOverlay;
use i_overlay::mesh::outline::offset::OutlineOffset;
use i_overlay::mesh::style::{LineJoin, OutlineStyle};

// Parameters and lengths below this are one point.
const TINY: f64 = 1e-9;

// How far apart slack samples lie along a stretch of a segment outside the free area.
const SLACK_SAMPLE_M: f64 = 0.01;

/// The free area of one level: outer contours counter-clockwise and holes clockwise, so the area
/// lies left of every edge.
pub(super) struct Free {
    contours: Vec<Vec<[f64; 2]>>,
    edges: Vec<[[f64; 2]; 2]>,
    wall_edges: Vec<[[f64; 2]; 2]>,
    // The plan boxes' union shrunk as the walls' is (`BUILD-06`, D2); `None` where the boxes
    // are the walls.
    bound_edges: Option<Vec<[[f64; 2]; 2]>>,
}

/// The distance between two points.
pub(super) fn distance(a: [f64; 2], b: [f64; 2]) -> f64 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

fn sub(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

fn cross(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

fn dot(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn along(a: [f64; 2], d: [f64; 2], t: f64) -> [f64; 2] {
    [a[0] + d[0] * t, a[1] + d[1] * t]
}

/// The point of segment `a`–`b` nearest `p`. O(1).
pub(super) fn closest_on_segment(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    let d = sub(b, a);
    let len2 = dot(d, d);
    if len2 < TINY {
        return a;
    }
    along(a, d, (dot(sub(p, a), d) / len2).clamp(0.0, 1.0))
}

/// Whether a way `a`, `b`, `c` passes straight through `b` (no turn of more than about 0.06°,
/// and onwards). O(1).
pub(super) fn passes_straight(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> bool {
    let (u, v) = (sub(b, a), sub(c, b));
    let scale = (dot(u, u) * dot(v, v)).sqrt();
    scale > TINY && cross(u, v).abs() <= 1e-3 * scale && dot(u, v) > 0.0
}

// Each contour counter-clockwise, so a non-zero fill unions overlapping polygons of either
// winding. O(points).
fn counter_clockwise<'a>(polygons: impl Iterator<Item = &'a [[f64; 2]]>) -> Vec<Vec<[f64; 2]>> {
    polygons
        .filter(|p| p.len() >= 3)
        .map(|p| {
            let area: f64 = (0..p.len())
                .map(|i| cross(p[i], p[(i + 1) % p.len()]))
                .sum();
            let mut p = p.to_vec();
            if area < 0.0 {
                p.reverse();
            }
            p
        })
        .collect()
}

fn ring_edges(contours: &[Vec<[f64; 2]>]) -> Vec<[[f64; 2]; 2]> {
    contours
        .iter()
        .flat_map(|c| (0..c.len()).map(move |i| [c[i], c[(i + 1) % c.len()]]))
        .collect()
}

// Even-odd containment over `edges` (closed rings). O(E).
fn even_odd(edges: &[[[f64; 2]; 2]], p: [f64; 2]) -> bool {
    let mut inside = false;
    for &[a, b] in edges {
        if (a[1] > p[1]) != (b[1] > p[1]) {
            let x = a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
            if p[0] < x {
                inside = !inside;
            }
        }
    }
    inside
}

// Every parameter `t` in (0, `limit`) at which `a + t d` meets an edge of `edges`, unsorted:
// proper crossings, touches, and both ends of an edge lying along it. O(E).
fn meetings(edges: &[[[f64; 2]; 2]], a: [f64; 2], d: [f64; 2], limit: f64, out: &mut Vec<f64>) {
    let len2 = dot(d, d);
    let len = len2.sqrt();
    for &[c, e] in edges {
        let r = sub(e, c);
        let ac = sub(c, a);
        let denom = cross(d, r);
        if denom.abs() <= TINY * len * dot(r, r).sqrt() {
            // Parallel: along the line only when collinear.
            if cross(ac, d).abs() <= TINY * len {
                for q in [c, e] {
                    let t = dot(sub(q, a), d) / len2;
                    if t > 0.0 && t < limit {
                        out.push(t);
                    }
                }
            }
            continue;
        }
        let t = cross(ac, r) / denom;
        let u = cross(ac, d) / denom;
        if (-TINY..=1.0 + TINY).contains(&u) && t > 0.0 && t < limit {
            out.push(t);
        }
    }
}

// The union of `polygons` shrunk by [`WALL_INSET_M`]: holes are kept clockwise, so the shrink
// moves every edge into the solid. Mitred, so a rectangle's corner stays square. O(overlay).
fn shrunk_union<'a>(polygons: impl Iterator<Item = &'a [[f64; 2]]>) -> Vec<Vec<[f64; 2]>> {
    let none: Vec<Vec<[f64; 2]>> = Vec::new();
    let union: Vec<Vec<[f64; 2]>> = counter_clockwise(polygons)
        .overlay(&none, OverlayRule::Subject, FillRule::NonZero)
        .into_iter()
        .flatten()
        .collect();
    if union.is_empty() {
        return Vec::new();
    }
    let style = OutlineStyle::new(-WALL_INSET_M).line_join(LineJoin::Miter(0.1));
    union.outline(&style).into_iter().flatten().collect()
}

// Where a ray `pos + t d` starting at `pos` leaves the closed rings `edges`: the first meeting
// past which it is outside; 0 when `pos` is outside; `None` when it never leaves. O(E log E).
fn ray_exit(edges: &[[[f64; 2]; 2]], pos: [f64; 2], d: [f64; 2], step: f64) -> Option<f64> {
    if !even_odd(edges, pos) {
        return Some(0.0);
    }
    let mut ts = Vec::new();
    meetings(edges, pos, d, 1.0, &mut ts);
    ts.sort_by(f64::total_cmp);
    ts.into_iter()
        .find(|&t| !even_odd(edges, along(pos, d, t + step)))
}

impl Free {
    /// The union of `areas` less the union of `walls` shrunk by [`WALL_INSET_M`]. Each is
    /// unioned first, so walls that touch stay one wall when shrunk. `bounds`, the parts' plan
    /// boxes where they are not the walls, are unioned and shrunk alike for the door link's
    /// reach. O(overlay).
    pub(super) fn new<'a>(
        areas: impl Iterator<Item = &'a [[f64; 2]]>,
        walls: impl Iterator<Item = &'a [[f64; 2]]>,
        bounds: Option<impl Iterator<Item = &'a [[f64; 2]]>>,
    ) -> Self {
        let none: Vec<Vec<[f64; 2]>> = Vec::new();
        let paved =
            counter_clockwise(areas).overlay(&none, OverlayRule::Subject, FillRule::NonZero);
        let shrunk = shrunk_union(walls);
        let paved: Vec<Vec<[f64; 2]>> = paved.into_iter().flatten().collect();
        let contours: Vec<Vec<[f64; 2]>> = if shrunk.is_empty() {
            paved
        } else {
            paved
                .overlay(&shrunk, OverlayRule::Difference, FillRule::NonZero)
                .into_iter()
                .flatten()
                .collect()
        };
        Self {
            edges: ring_edges(&contours),
            wall_edges: ring_edges(&shrunk),
            bound_edges: bounds.map(|bounds| ring_edges(&shrunk_union(bounds))),
            contours,
        }
    }

    /// Whether `p` is in the free area or within [`PAVING_SLACK_M`] of it. O(E).
    pub(super) fn inside(&self, p: [f64; 2]) -> bool {
        even_odd(&self.edges, p) || self.near_outline(p)
    }

    fn near_outline(&self, p: [f64; 2]) -> bool {
        self.edges
            .iter()
            .any(|&[a, b]| distance(p, closest_on_segment(p, a, b)) <= PAVING_SLACK_M)
    }

    /// Whether the segment `a`–`b` stays in the free area (within the slack): split where it
    /// meets the outline, each stretch strictly inside at its middle, or within the slack along
    /// its length (sampled every centimetre). O(E log E), plus O(E) per sample of a stretch
    /// outside, which only the slack's narrow gaps and runs along an outline reach.
    pub(super) fn visible(&self, a: [f64; 2], b: [f64; 2]) -> bool {
        let d = sub(b, a);
        let len = distance(a, b);
        if len < TINY {
            return self.inside(a);
        }
        let mut ts = vec![0.0, 1.0];
        meetings(&self.edges, a, d, 1.0, &mut ts);
        ts.sort_by(f64::total_cmp);
        ts.windows(2).all(|w| {
            let (t0, t1) = (w[0], w[1]);
            if (t1 - t0) * len < TINY {
                return true;
            }
            let mid = along(a, d, (t0 + t1) * 0.5);
            if even_odd(&self.edges, mid) {
                return true;
            }
            if !self.near_outline(mid) {
                return false;
            }
            let samples = (((t1 - t0) * len) / SLACK_SAMPLE_M).ceil() as usize;
            (1..samples)
                .all(|k| self.near_outline(along(a, d, t0 + (t1 - t0) * k as f64 / samples as f64)))
        })
    }

    /// The free area's reflex corners (interior angle over 180°), in contour and vertex order:
    /// the only points a shortest way bends at. O(E).
    pub(super) fn reflex_corners(&self) -> Vec<[f64; 2]> {
        let mut out = Vec::new();
        for c in &self.contours {
            let n = c.len();
            for i in 0..n {
                let (a, p, b) = (c[(i + n - 1) % n], c[i], c[(i + 1) % n]);
                let (u, v) = (sub(p, a), sub(b, p));
                // The area lies left of every edge: a right turn is a reflex corner.
                if cross(u, v) < -1e-9 * (dot(u, u) * dot(v, v)).sqrt() {
                    out.push(p);
                }
            }
        }
        out
    }

    /// The door link's foot: from `pos` along unit `forward` until out of the walls, then the
    /// first point on the paving within [`DOOR_LINK_REACH_M`] past there or past the plan
    /// boxes, whichever is further (`BUILD-06`, D2). `None` when the ray never leaves the walls
    /// or finds no paving in reach. O(E log E).
    pub(super) fn foot(&self, pos: [f64; 2], forward: [f64; 2]) -> Option<[f64; 2]> {
        // Far enough to leave any lot.
        const RAY_M: f64 = 1000.0;
        let d = [forward[0] * RAY_M, forward[1] * RAY_M];
        let step = 1e-6 / RAY_M;
        let exit = ray_exit(&self.wall_edges, pos, d, step)?;
        let at = along(pos, d, exit);
        if self.inside(at) {
            return Some(at);
        }
        // The walls lie inside the boxes, so the ray leaves the boxes no sooner.
        let bounds_exit = self
            .bound_edges
            .as_deref()
            .and_then(|edges| ray_exit(edges, pos, d, step))
            .unwrap_or(exit);
        let reach = exit.max(bounds_exit) + DOOR_LINK_REACH_M / RAY_M;
        let mut ts = Vec::new();
        meetings(&self.edges, pos, d, reach, &mut ts);
        ts.sort_by(f64::total_cmp);
        ts.into_iter()
            .filter(|&t| t > exit)
            .map(|t| along(pos, d, t))
            .find(|&p| self.inside(p))
    }

    /// Where the free area meets `street`'s lot line, each stretch at least [`MIN_PORTAL_M`]
    /// long, in order along the line. The line is split where an edge crosses it and at the
    /// foot of every corner within the slack of it; a stretch belongs when its middle is
    /// inside. O(E log E).
    pub(super) fn portals(&self, street: &WalkStreet) -> Vec<[[f64; 2]; 2]> {
        let n = street.outward;
        let axis = [-n[1], n[0]];
        let at = |s: f64| {
            [
                n[0] * street.edge + axis[0] * s,
                n[1] * street.edge + axis[1] * s,
            ]
        };
        let h = street.half_along;
        let mut ss = vec![-h, h];
        for &[c, e] in &self.edges {
            let (dc, de) = (dot(c, n) - street.edge, dot(e, n) - street.edge);
            if dc.abs() <= PAVING_SLACK_M {
                ss.push(dot(c, axis));
            }
            if dc * de < 0.0 {
                ss.push(dot(along(c, sub(e, c), dc / (dc - de)), axis));
            }
        }
        let mut ss: Vec<f64> = ss.into_iter().map(|s| s.clamp(-h, h)).collect();
        ss.sort_by(f64::total_cmp);
        ss.dedup_by(|a, b| (*a - *b).abs() < TINY);
        let mut runs: Vec<[f64; 2]> = Vec::new();
        for w in ss.windows(2) {
            if !self.inside(at((w[0] + w[1]) * 0.5)) {
                continue;
            }
            match runs.last_mut() {
                Some(run) if (run[1] - w[0]).abs() < TINY => run[1] = w[1],
                _ => runs.push([w[0], w[1]]),
            }
        }
        runs.into_iter()
            .filter(|r| r[1] - r[0] >= MIN_PORTAL_M)
            .map(|[s0, s1]| [at(s0), at(s1)])
            .collect()
    }
}
