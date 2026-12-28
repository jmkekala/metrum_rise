// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `sweeps` that other test modules use too.

use crate::simulation::parcels::blocks::RoadBlock;
use crate::simulation::parcels::check::frontage_flags;
use crate::simulation::parcels::fixtures::{RawBlock, generated_key};
use crate::simulation::parcels::frontage::cut::{Cut, CutRecord, FrontageCut, NoParcels, cut_block};
use crate::simulation::parcels::frontage::lines::LineValue;
use crate::simulation::parcels::frontage::matching::{BlockZoning, Zoned, edge_starts, side_lengths};
use crate::simulation::parcels::frontage::tests::{
    CUT_USES, Tally, closed_at, cut_and_check, test_road_blocks,
};
use crate::simulation::parcels::generate::{Rng, generated_block};
use crate::simulation::parcels::geom::{dot, len2, sub};
use crate::simulation::parcels::types::{
    Block, BlockInput, BuiltParcel, EdgeKind, ParcelKind, Point,
};
use rayon::prelude::*;

/// A pattern: for a side's index and length, its stretches `(start, end, cut index)`.
pub(crate) type Pattern = fn(usize, i64) -> Vec<(i64, i64, usize)>;

/// The sweeps: a name and a pattern, each cut index naming [`CUT_USES`]' land use.
pub(crate) const PATTERNS: [(&str, Pattern); 13] = [
    ("houses, the middle half of every side", |_, l| {
        vec![(l / 4, 3 * l / 4, 0)]
    }),
    ("shops, the middle half of every side", |_, l| {
        vec![(l / 4, 3 * l / 4, 2)]
    }),
    ("city, the middle half of every side", |_, l| {
        vec![(l / 4, 3 * l / 4, 1)]
    }),
    ("alternate sides, houses and shops", |s, l| {
        vec![(0, l, 2 * (s % 2))]
    }),
    ("alternate sides, city and industry", |s, l| {
        vec![(0, l, 1 + 2 * (s % 2))]
    }),
    ("three cuts, side by side", |s, l| vec![(0, l, s % 3)]),
    ("four cuts, side by side", |s, l| vec![(0, l, s % 4)]),
    ("four cuts on the quarters of every side", |s, l| {
        (0..4usize)
            .map(|k| (k as i64 * l / 4, (k as i64 + 1) * l / 4, (k + s) % 4))
            .collect()
    }),
    ("ends at every tenth of a side, cuts in turn", |s, l| {
        (0..10usize)
            .map(|k| {
                (
                    k as i64 * l / 10,
                    (k as i64 + 1) * l / 10,
                    [0, 2, 1, 3][(k + s) % 4],
                )
            })
            .collect()
    }),
    // the two strips cuts (`PARCEL-86`): the apartments' rows after the houses'
    ("alternate sides, houses and apartments", |s, l| {
        vec![(0, l, 4 * (s % 2))]
    }),
    ("five cuts, side by side", |s, l| vec![(0, l, s % 5)]),
    ("houses and apartments in turn on the quarters of every side", |s, l| {
        (0..4usize)
            .map(|k| (k as i64 * l / 4, (k as i64 + 1) * l / 4, 4 * ((k + s) % 2)))
            .collect()
    }),
    ("ends at every fifth of a side, five cuts in turn", |s, l| {
        (0..5usize)
            .map(|k| (k as i64 * l / 5, (k as i64 + 1) * l / 5, [0, 4, 2, 1, 3][(k + s) % 5]))
            .collect()
    }),
];

/// The zoning of `block` by `pattern`.
pub(crate) fn zoning_by(block: &RoadBlock, pattern: Pattern) -> BlockZoning {
    let normal = Block::new(&block.input).unwrap();
    let lengths = side_lengths(&normal);
    let mut z = BlockZoning::unzoned(lengths.len());
    for (side, &l) in lengths.iter().enumerate() {
        for (start, end, k) in pattern(side, l) {
            if end > start {
                z.sides[side].push(Zoned {
                    start,
                    end,
                    value: LineValue::Land(CUT_USES[k]),
                });
            }
        }
    }
    z
}

/// The test blocks, those the split accepts, as closed blocks at the origin.
pub(crate) fn test_blocks() -> Vec<RoadBlock> {
    test_road_blocks().into_iter().map(|(_, b)| b).collect()
}

// A run of one cut: its side, where it starts and ends along it.
type Run = (usize, i64, i64);

/// What bar F1-4 measures (split by cause in round F1c, bar F1c-4): free parcels' frontage edges
/// by geometry on the curb of their run's side outside every run of their cut, each by its cause,
/// and how far a free parcel lies beyond the perpendicular to the curb at an end of its run inside
/// its side. Causes: (a) `slid`, a strip whose side line slid along the next curb edge where the
/// curb turns under 135 degrees at its run's end (section 7.3, step 2: by design); (b)
/// `other_run`, a box-split parcel's edge within its cut's land of step 2 (the union of its runs'
/// reaches as section 3.10 lays them: another run's apron, a curb return carried round to the next
/// street, a quarter circle at the block's own land edge; by design); (c) `on_unzoned`, any other:
/// curb no line of its cut zones and outside its cut's reach, a fault. The overshoot likewise,
/// measured on the parcel whose frontage ends at the run's end: a vertex beyond the perpendicular
/// within the cut's land of step 2 (the box split's reach, the strips' claim at their depth: land
/// behind zoned frontage, as where a strip's frontage runs round a bend) is (b), one at a run's
/// end where the curb turns under 135 degrees is (a), each kept apart; any other is the
/// overshoot proper.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Beyond {
    pub(crate) on_unzoned: u64,
    pub(super) slid: u64,
    pub(super) other_run: u64,
    pub(crate) strips_mm: f64,
    pub(crate) box_mm: f64,
    pub(super) slid_mm: f64,
    pub(super) other_run_mm: f64,
    /// Runs (zoned stretches of one cut) that no free parcel of their cut fronts on, by kind
    /// (round F1d): the cut's land could not be made; the run shorter than the cut's `W`; the
    /// cut's land all taken; the cut's land too small for a parcel; the cut gave parcels
    /// elsewhere in the block but none on this run.
    pub(super) empty_runs: [u64; 5],
}

impl Beyond {
    pub(crate) fn add(&mut self, o: &Beyond) {
        self.on_unzoned += o.on_unzoned;
        self.slid += o.slid;
        self.other_run += o.other_run;
        self.strips_mm = self.strips_mm.max(o.strips_mm);
        self.box_mm = self.box_mm.max(o.box_mm);
        self.slid_mm = self.slid_mm.max(o.slid_mm);
        self.other_run_mm = self.other_run_mm.max(o.other_run_mm);
        for k in 0..5 {
            self.empty_runs[k] += o.empty_runs[k];
        }
    }

    /// One line: the three causes and the overshoots.
    pub(crate) fn line(&self) -> String {
        format!(
            "F1-4: on unzoned curb (c) {}, (a) slid {}, (b) in the cut's reach {} | beyond the run's end: strips {:.1} mm, box split {:.1} mm, (a) slid {:.1} mm, (b) in the cut's reach {:.1} mm | runs without a parcel: failed {}, short {}, taken {}, too small {}, others of a cut with parcels {}",
            self.on_unzoned,
            self.slid,
            self.other_run,
            self.strips_mm,
            self.box_mm,
            self.slid_mm,
            self.other_run_mm,
            self.empty_runs[0],
            self.empty_runs[1],
            self.empty_runs[2],
            self.empty_runs[3],
            self.empty_runs[4]
        )
    }
}

// The place of `p` along edge `e` of `whole`, in millimetres along its side.
fn along(whole: &Block, starts: &[i64], e: usize, p: Point) -> i64 {
    let (a, b) = whole.edge(e);
    let d = sub(b, a);
    let l = i128::from(super::super::matching::edge_length(whole, e));
    let t = dot(sub(p, a), d).clamp(0, len2(d));
    starts[e] + ((2 * t * l + len2(d)) / (2 * len2(d))) as i64
}

// The point at `m` millimetres along side edge `e`, in floats.
fn at_along(whole: &Block, starts: &[i64], e: usize, m: i64) -> [f64; 2] {
    let (a, b) = whole.edge(e);
    let l = super::super::matching::edge_length(whole, e).max(1);
    let t = ((m - starts[e]) as f64 / l as f64).clamp(0.0, 1.0);
    [
        a[0] as f64 + (b[0] - a[0]) as f64 * t,
        a[1] as f64 + (b[1] - a[1]) as f64 * t,
    ]
}

// The land of step 2 of each cut (section 20.3): its copy's land within the reach of its zoned
// frontage as section 3.10 lays it (aprons, the triangles of turns, curb returns carried round to
// the next street, quarter circles where a frontage stops at the block's own land edge; square at
// unzoned curb), without built parcels and with nothing taken out, as contours read by the
// non-zero rule; `None` when that is the whole copy.
//
// For the strips, the cut's claim instead (step 2.3): the same shapes at the profile's depth,
// each a polygon of its own (read as their union).
fn reach_of(block: &RoadBlock, record: &CutRecord) -> Option<Vec<Vec<Point>>> {
    use crate::simulation::parcels::blocks::{Taken, claim_shapes, frontage_land};
    let mut input = super::super::cut::input_of(&record.copy);
    input.built.clear();
    let profile = record.cut.profile();
    if profile.method == crate::simulation::parcels::types::SplitMethod::Strips {
        let mut shapes = Vec::new();
        claim_shapes(&input, &record.unzoned, profile.depth, &mut shapes);
        mitre_caps(&input, profile.depth, &mut shapes);
        for shape in &mut shapes {
            if crate::simulation::parcels::geom::twice_area(shape) < 0 {
                shape.reverse();
            }
        }
        return Some(shapes);
    }
    let copy = RoadBlock {
        land: block.land,
        origin: block.origin,
        input,
    };
    let land = frontage_land(&copy, &record.unzoned, &Taken::NOTHING, profile.rect_depth);
    (!land.reach.is_empty()).then_some(land.reach)
}

// The caps the strips' rear reaches past the claim's turn triangles (round F1d): where the curb
// turns away from the land between two edges that lay shapes (street edges and curb returns of
// the copy), the claim fills the turn with the triangle of the vertex and its two aprons' far
// corners, while the strips' rear (section 7.3, the skeleton's offset) runs to the mitre point,
// `depth / cos(theta / 2)` from the vertex for a turn of `theta`. Each cap is the vertex, the two
// far corners and the mitre point between them, in floats rounded to the lattice; turns past
// 140 degrees, whose mitre the skeleton cuts off, are left out.
fn mitre_caps(input: &BlockInput, depth: i64, out: &mut Vec<Vec<Point>>) {
    let p = &input.outline;
    let n = p.len();
    let lays = |i: usize| matches!(input.edge_kind[i], EdgeKind::Street | EdgeKind::CurbReturn);
    let d = depth as f64;
    let normal = |a: Point, b: Point| {
        let (x, y) = ((b[0] - a[0]) as f64, (b[1] - a[1]) as f64);
        let l = x.hypot(y).max(1.0);
        // the land is on the left of the counter-clockwise outline
        [-y / l, x / l]
    };
    for i in 0..n {
        let before = (i + n - 1) % n;
        if !lays(before) || !lays(i) {
            continue;
        }
        let (u, v, w) = (p[before], p[i], p[(i + 1) % n]);
        // a turn to the right of the counter-clockwise outline turns away from the land
        if crate::simulation::parcels::geom::cross(sub(v, u), sub(w, v)) >= 0 {
            continue;
        }
        let (n1, n2) = (normal(u, v), normal(v, w));
        let c = 1.0 + n1[0] * n2[0] + n1[1] * n2[1];
        if c < 0.47 {
            continue;
        }
        let at = |x: f64, y: f64| [v[0] + x.round() as i64, v[1] + y.round() as i64];
        out.push(vec![
            v,
            at(d * n1[0], d * n1[1]),
            at(d * (n1[0] + n2[0]) / c, d * (n1[1] + n2[1]) / c),
            at(d * n2[0], d * n2[1]),
        ]);
    }
}

// Whether `p` lies in `reach` (of non-zero winding, or within 2 mm of a contour: the overlay
// rounds the contours' crossings, and a parcel's frontage lies on the curb within the lattice
// rounding); everywhere when `None`.
fn in_reach(reach: &Option<Vec<Vec<Point>>>, p: Point) -> bool {
    use crate::simulation::parcels::geom::{Place, point_in_polygon, twice_area};
    let Some(contours) = reach else {
        return true;
    };
    let mut winding = 0;
    for c in contours {
        match point_in_polygon(c, p) {
            Place::Outside => {}
            Place::Inside => winding += twice_area(c).signum(),
            _ => return true,
        }
    }
    winding != 0 || contours.iter().any(|c| near_ring(c, p))
}

// Whether `p` lies within 2 mm of the ring `c`. `O(r)`.
fn near_ring(c: &[Point], p: Point) -> bool {
    let k = crate::simulation::parcels::blocks::nearest_edge(c, p);
    segment_distance(p, c[k], c[(k + 1) % c.len()]) <= 2.0
}

// The distance from `p` to the segment from `a` to `b`, in floats.
fn segment_distance(p: Point, a: Point, b: Point) -> f64 {
    let (dx, dy) = ((b[0] - a[0]) as f64, (b[1] - a[1]) as f64);
    let (px, py) = ((p[0] - a[0]) as f64, (p[1] - a[1]) as f64);
    let l2 = (dx * dx + dy * dy).max(1.0);
    let t = ((px * dx + py * dy) / l2).clamp(0.0, 1.0);
    (px - t * dx).hypot(py - t * dy)
}

// The interior angle under 135 degrees at the end of a run at `end` along its side (`at_start`:
// the run's start), where the curb turns into its next piece: the end at an outline vertex
// (within 2 mm) at which the counter-clockwise outline turns left by more than 45 degrees.
fn sharp_turn_at(whole: &Block, starts: &[i64], side: usize, end: i64, at_start: bool) -> bool {
    let n = whole.outline().len();
    let s = whole.sides()[side];
    (0..s.edge_count as usize)
        .map(|k| (s.first_edge as usize + k) % n)
        .any(|e| {
            let l = super::super::matching::edge_length(whole, e);
            let vertex = if at_start { starts[e] } else { starts[e] + l };
            if (vertex - end).abs() > 2 {
                return false;
            }
            let (d1, d2) = if at_start {
                let (a, b) = whole.edge((e + n - 1) % n);
                let (c, d) = whole.edge(e);
                (sub(b, a), sub(d, c))
            } else {
                let (a, b) = whole.edge(e);
                let (c, d) = whole.edge((e + 1) % n);
                (sub(b, a), sub(d, c))
            };
            let (x, y) = (
                crate::simulation::parcels::geom::cross(d1, d2) as f64,
                dot(d1, d2) as f64,
            );
            x.atan2(y).to_degrees() > 45.0
        })
}

// The middle of two lattice points, rounded down.
fn mid(a: Point, b: Point) -> Point {
    [(a[0] + b[0]).div_euclid(2), (a[1] + b[1]).div_euclid(2)]
}

/// Bar F1-4 on one cut, split by cause (round F1c): see [`Beyond`].
pub(super) fn beyond(block: &RoadBlock, zoning: &BlockZoning, cut: &FrontageCut) -> Beyond {
    let whole = Block::new(&block.input).unwrap();
    let starts = edge_starts(&whole);
    let lengths = side_lengths(&whole);
    let n = whole.outline().len();
    let mut out = Beyond::default();
    let mut flags = Vec::new();
    // the runs some free parcel of their cut fronts on
    let mut hit: Vec<(Cut, Run)> = Vec::new();
    for i in 0..cut.free as usize {
        let p = &cut.parcels[i];
        let c = cut.cut_of(i).unwrap();
        let runs: Vec<Run> = (zoning.sides.iter().enumerate())
            .flat_map(|(s, z)| {
                z.iter()
                    .filter(|z| z.value.land_use().is_some_and(|u| c.holds(u)))
                    .map(move |z| (s, z.start, z.end))
            })
            .collect();
        // runs of one cut: neighbouring pieces joined
        let mut joined: Vec<Run> = Vec::new();
        for r in runs {
            match joined.last_mut() {
                Some(last) if last.0 == r.0 && last.2 == r.1 => last.2 = r.2,
                _ => joined.push(r),
            }
        }
        frontage_flags(&whole, &p.polygon, &mut flags);
        let v = p.polygon.len();
        // each frontage edge: its side, where it lies along it, the run that holds it, its ends
        let mut edges: Vec<(usize, i64, i64, Option<Run>, Point, Point)> = Vec::new();
        for k in (0..v).filter(|&k| flags[k]) {
            let (x0, x1) = (p.polygon[k], p.polygon[(k + 1) % v]);
            let Some(e) = (0..n).find(|&e| {
                let (a, b) = whole.edge(e);
                whole.edge_kinds()[e] == EdgeKind::Street
                    && dot(sub(x1, x0), sub(b, a)) > 0
                    && [x0, x1].iter().all(|&x| {
                        // within the street edge's extent too, as `frontage_flags` reads it
                        // (round F1c: an edge on another street edge's line was read on this
                        // one and counted at its clamped end)
                        let c = crate::simulation::parcels::geom::cross(sub(b, a), sub(x, a));
                        let t = dot(sub(x, a), sub(b, a));
                        c >= 0 && c * c <= 2 * len2(sub(b, a)) && t >= 0 && t <= len2(sub(b, a))
                    })
            }) else {
                continue;
            };
            let s = whole.edge_sides()[e] as usize;
            let (s0, s1) = (along(&whole, &starts, e, x0), along(&whole, &starts, e, x1));
            let run = (joined.iter()).find(|r| r.0 == s && r.1 - 2 <= s0 && s1 <= r.2 + 2);
            if let Some(&r) = run.filter(|_| s1 > s0) {
                hit.push((c, r));
            }
            edges.push((s, s0, s1, run.copied(), x0, x1));
        }
        // the parcel's run: the one holding its longest frontage edge; an edge on the same
        // side outside every run of the cut fronts on curb its cut does not zone (an edge along
        // another side's curb at a corner is the strips' slide along a wall, section 20.3,
        // example 6, or the box split's land carried round a curb return, 3.10)
        let Some(&(_, _, _, Some(own), _, _)) = (edges.iter())
            .filter(|x| x.3.is_some())
            .max_by_key(|x| x.2 - x.1)
        else {
            continue;
        };
        let (s, r0, r1) = own;
        let strip = matches!(p.kind, ParcelKind::Strip | ParcelKind::DeadEnd);
        let record = cut.cuts.iter().find(|r| r.cut == c).unwrap();
        let reach = reach_of(block, record);
        let in_other = |q: Point| in_reach(&reach, q);
        let on_edge = |q: Point| near_ring(whole.outline(), q);
        // on a closed side (a whole ring) its two ends are one point (round F1d: F1c's measure
        // did not join them, and counted a strip slid across them as (c))
        let gap = |a: i64, b: i64| {
            let g = (a - b).abs();
            if whole.sides()[s].closed {
                g.min(lengths[s] - g)
            } else {
                g
            }
        };
        // the parcel's edges on its side's curb outside every run of its cut, and of them those
        // that run on from a run's end edge after edge (round F1d: a side line slid along a
        // curved wall lies on several edges, of which F1c read only the one at the run's end)
        let outside: Vec<(i64, i64)> = (edges.iter())
            .filter(|x| x.0 == s && x.3.is_none())
            .map(|x| (x.1, x.2))
            .collect();
        let chain = |end: i64, after: bool| {
            let mut on: Vec<(i64, i64)> = Vec::new();
            let mut at = end;
            while let Some(&e) = outside
                .iter()
                .find(|e| !on.contains(e) && gap(if after { e.0 } else { e.1 }, at) <= 2)
            {
                on.push(e);
                at = if after { e.1 } else { e.0 };
            }
            on
        };
        let (from_r1, to_r0) = (chain(r1, true), chain(r0, false));
        for x in edges.iter().filter(|x| x.0 == s && x.3.is_none()) {
            // the strips' own rules: a side line slid along the next curb edge where the curb
            // turns under 135 degrees at the run's end, or a row that reached the facing curb
            // of its own side within its depth (a narrow block or a side facing itself; the
            // facing curb is a standing edge in the copy, 7.3 steps 2 and 3)
            let depth = c.profile().depth as f64 + 2.0;
            let facing = |x: &(usize, i64, i64, Option<Run>, Point, Point)| {
                let m = mid(x.4, x.5);
                (edges.iter()).filter(|y| y.3 == Some(own)).any(|y| {
                    dot(sub(x.5, x.4), sub(y.5, y.4)) < 0 && segment_distance(m, y.4, y.5) <= depth
                })
            };
            // a row that reached its own side's curb within the cut's claim (its depth from the
            // run's frontage, mitred at bends): the side bends back on itself, the curb meets the
            // row at any angle (round F1d: F1c read only curb facing the row, antiparallel)
            let in_claim = in_other(x.4) && in_other(x.5) && in_other(mid(x.4, x.5));
            let slid = strip
                && (from_r1.contains(&(x.1, x.2)) && sharp_turn_at(&whole, &starts, s, r1, false)
                    || to_r0.contains(&(x.1, x.2)) && sharp_turn_at(&whole, &starts, s, r0, true)
                    || facing(x)
                    || in_claim);
            if slid {
                out.slid += 1;
            } else if !strip && in_other(x.4) && in_other(x.5) && in_other(mid(x.4, x.5)) {
                out.other_run += 1;
            } else {
                out.on_unzoned += 1;
                if std::env::var("F1_VERBOSE").is_ok() {
                    eprintln!(
                        "F1_UNZONED block {:016x} {:?} {:?} side {s} of {} run ({r0}, {r1}) edge ({}, {}) in the claim {} closed {} runs {:?} parcel {:?}",
                        block.input.key,
                        p.kind,
                        c,
                        lengths[s],
                        x.1,
                        x.2,
                        in_claim,
                        whole.sides()[s].closed,
                        joined.iter().filter(|r| r.0 == s).collect::<Vec<_>>(),
                        p.polygon
                    );
                }
            }
        }
        // each end of the run inside its side at which the parcel's frontage ends: the end's
        // point and the edge's direction there (a parcel elsewhere along a curved run is not
        // measured against the end's half-plane)
        let side = whole.sides()[s];
        for (end, inward) in [(r0, 1i128), (r1, -1i128)] {
            if end <= 0 || end >= lengths[s] {
                continue;
            }
            if !edges
                .iter()
                .any(|x| x.3 == Some(own) && (x.1 - end).abs().min((x.2 - end).abs()) <= 2)
            {
                continue;
            }
            let Some(e) = (0..side.edge_count as usize)
                .map(|k| (side.first_edge as usize + k) % n)
                .find(|&e| {
                    starts[e] <= end
                        && end <= starts[e] + super::super::matching::edge_length(&whole, e)
                })
            else {
                continue;
            };
            let (a, b) = whole.edge(e);
            let d = sub(b, a);
            let at = at_along(&whole, &starts, e, end);
            let length = (len2(d) as f64).sqrt();
            let sharp = strip && sharp_turn_at(&whole, &starts, s, end, inward == 1);
            for &q in &p.polygon {
                let along =
                    (q[0] as f64 - at[0]) * d[0] as f64 + (q[1] as f64 - at[1]) * d[1] as f64;
                let over = -(inward as f64) * along / length;
                if over <= 0.0 {
                    continue;
                }
                // a strip's vertex on the block's own edge: its side line slid along a standing
                // edge, or its row ran across a shallow block to the other street (7.3, steps 2
                // and 3)
                let sharp = sharp || (strip && on_edge(q));
                if over > 2.0 && !sharp && !in_other(q) && std::env::var("F1_VERBOSE").is_ok() {
                    eprintln!(
                        "F1_OVERSHOOT block {:016x} {:?} {c:?} {over:.1} mm: vertex {q:?}, side {s} run ({r0}, {r1}); parcel {:?}",
                        block.input.key, p.kind, p.polygon
                    );
                }
                let slot = if in_other(q) {
                    &mut out.other_run_mm
                } else if sharp {
                    &mut out.slid_mm
                } else if strip {
                    &mut out.strips_mm
                } else {
                    &mut out.box_mm
                };
                *slot = slot.max(over);
            }
        }
    }
    empty_runs(block, zoning, cut, &hit, &mut out);
    out
}

// The runs no free parcel of their cut fronts on, counted by kind into `out.empty_runs` (round
// F1d; see `Beyond`), and printed with `F1_VERBOSE`.
fn empty_runs(
    block: &RoadBlock,
    zoning: &BlockZoning,
    cut: &FrontageCut,
    hit: &[(Cut, Run)],
    out: &mut Beyond,
) {
    for record in &cut.cuts {
        let c = record.cut;
        let mut joined: Vec<Run> = Vec::new();
        for (s, z) in zoning.sides.iter().enumerate() {
            for z in z.iter().filter(|z| z.value.land_use().is_some_and(|u| c.holds(u))) {
                match joined.last_mut() {
                    Some(last) if last.0 == s && last.2 == z.start => last.2 = z.end,
                    _ => joined.push((s, z.start, z.end)),
                }
            }
        }
        for r in joined {
            if hit.contains(&(c, r)) {
                continue;
            }
            let kind = match record.no_parcels {
                Some(NoParcels::Failed(_)) => 0,
                _ if r.2 - r.1 < c.profile().rect_width => 1,
                Some(NoParcels::Taken) => 2,
                Some(NoParcels::TooSmall) => 3,
                None => 4,
            };
            out.empty_runs[kind] += 1;
            if std::env::var("F1_VERBOSE").is_ok() && kind != 1 {
                eprintln!(
                    "F1_EMPTY block {:016x} {c:?} kind {kind} {:?} side {} run ({}, {}) built {}",
                    block.input.key,
                    record.no_parcels,
                    r.0,
                    r.1,
                    r.2,
                    block.input.built.len()
                );
            }
        }
    }
}

// Each cut of `cut` whose land could not be made, with its cause, printed with `F1_VERBOSE`
// (round F1d).
fn print_failed(set: &str, pattern: &str, block: &RoadBlock, cut: &FrontageCut) {
    if std::env::var("F1_VERBOSE").is_err() {
        return;
    }
    for r in &cut.cuts {
        if let Some(NoParcels::Failed(cause)) = r.no_parcels {
            eprintln!(
                "F1_FAILED {set}: {pattern}: block {:016x} {:?} {cause:?} built {}",
                block.input.key,
                r.cut,
                block.input.built.len()
            );
        }
    }
}

/// Every third free parcel of `cut` built: `block` with them as built parcels.
pub(crate) fn with_a_third_built(block: &RoadBlock, cut: &FrontageCut) -> RoadBlock {
    let mut built = block.clone();
    built.input.built.extend(
        (cut.parcels[..cut.free as usize].iter().step_by(3)).map(|p| BuiltParcel {
            polygon: p.polygon.clone(),
        }),
    );
    built
}

/// One sweep over `blocks`: each pattern, then the rezoning with a third built (the block zoned
/// whole for houses and cut, every third parcel built, then zoned by `rezone`). Prints one line
/// per pattern and returns the tallies and F1-4's measure summed.
pub(crate) fn sweep(
    name: &str,
    blocks: &[RoadBlock],
    patterns: &[(&str, Pattern)],
    rezone: &[(&str, Pattern)],
) -> (Tally, Beyond) {
    let (mut all, mut far) = (Tally::default(), Beyond::default());
    let mut run = |label: String, made: Vec<(Tally, Beyond, u64)>| {
        let (mut t, mut b, mut built) = (Tally::default(), Beyond::default(), 0);
        for (x, y, z) in &made {
            t.add(x);
            b.add(y);
            built += z;
        }
        eprintln!(
            "F1_SWEEP {name}: {label}{}: {} | {}",
            if built > 0 {
                format!(" ({built} built)")
            } else {
                String::new()
            },
            t.line(),
            b.line()
        );
        all.add(&t);
        far.add(&b);
    };
    for &(label, pattern) in patterns {
        let made: Vec<(Tally, Beyond, u64)> = crate::thread_pools::install(|| {
            (blocks.par_iter())
                .map(|block| {
                    let z = zoning_by(block, pattern);
                    let mut t = Tally::default();
                    let b = cut_and_check(block, &z, &mut t)
                        .map(|cut| {
                            print_failed(name, label, block, &cut);
                            beyond(block, &z, &cut)
                        })
                        .unwrap_or_default();
                    (t, b, 0)
                })
                .collect()
        });
        run(label.to_string(), made);
    }
    for &(label, pattern) in rezone {
        let made: Vec<(Tally, Beyond, u64)> = crate::thread_pools::install(|| {
            (blocks.par_iter())
                .map(|block| {
                    let houses = zoning_by(block, |_, l| vec![(0, l, 0)]);
                    let mut t = Tally::default();
                    let Some(first) = cut_block(block, &houses) else {
                        return (t, Beyond::default(), 0);
                    };
                    let built = with_a_third_built(block, &first);
                    let count = (built.input.built.len() - block.input.built.len()) as u64;
                    let z = zoning_by(&built, pattern);
                    let b = cut_and_check(&built, &z, &mut t)
                        .map(|cut| {
                            print_failed(name, label, &built, &cut);
                            beyond(&built, &z, &cut)
                        })
                        .unwrap_or_default();
                    (t, b, count)
                })
                .collect()
        });
        run(format!("rezoned with a third built, {label}"), made);
    }
    (all, far)
}

/// `count` generated blocks of section 13, item 3 (seed 13), as closed blocks at the origin.
pub(crate) fn generated(count: u64) -> Vec<RoadBlock> {
    (0..count)
        .filter_map(|case| {
            let raw: RawBlock = generated_block(&mut Rng::for_case(13, case))?;
            Some(closed_at(&raw.to_block(generated_key()).ok()?, [0, 0]))
        })
        .collect()
}

// The zonings of `PARCEL-86`'s sweeps: apartments alone, with houses on alternate sides and on
// the quarters of every side, and among all five cuts.
pub(crate) fn apartment_patterns() -> [(&'static str, Pattern); 4] {
    let pick = |name: &str| PATTERNS.iter().copied().find(|p| p.0 == name).unwrap();
    [
        ("apartments on every side", |_, l| vec![(0, l, 4)]),
        pick("alternate sides, houses and apartments"),
        pick("houses and apartments in turn on the quarters of every side"),
        pick("ends at every fifth of a side, five cuts in turn"),
    ]
}

// The reach rule of section 3.10 alone with built parcels (bar F1b-3): every test block and
// every block of the game's sets cut for houses, every third parcel built, then the reach
// rule's roots for shops, each root checked with the built parcels it holds. Counted: roots
// holding a built parcel only in part (the hole cut of section 3.6 ran through one, or the
// rounding at the curb left a fraction of a millimetre of one out, before round F1b), faults
// of the kernel's check, and blocks given whole with built parcels whose roots without them
// were made (the roots could not be made).
//
// The blocks given whole are pinned by key (section 20.14, round P7d). Round F1c's two,
// `8557aaee4b181fb3` and `8c01c0b3091e7234`, are holes no line cuts (section 3.6; pinned in the
// default suite by `two_test_blocks_are_given_whole_with_a_third_built`). Two more since the
// houses' rectangle of 18 x 22 m (section 5.3), neither a fault: on each a strip's frontage is
// shorter than the new `W` of 18 m (17.4 m on `f85d9f9168f9059f`, 8.2 + 8.0 m round a bend on
// `1d7c18516d7c5ccf`), so the cut leaves that piece out, has one parcel fewer, and "every third
// built" then builds the next parcel, which reaches past the streets' reach; the built parcels
// and the reach cover the whole block, so the rule gives the block as it is (section 3.10; on
// `f85d9f9168f9059f` as its one root, which is the block itself). With 14 x 18 m both pieces
// are parcels, the deep parcel stays free and the roots are trimmed.
pub(crate) const GIVEN_WHOLE_WITH_A_THIRD_BUILT: [u64; 4] = [
    0x1d7c_1851_6d7c_5ccf,
    0x8557_aaee_4b18_1fb3,
    0x8c01_c0b3_091e_7234,
    0xf85d_9f91_68f9_059f,
];
