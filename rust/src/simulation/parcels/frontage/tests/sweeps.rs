// SPDX-License-Identifier: GPL-3.0-or-later

//! The sweeps of section 20.12 as tests (bars F1-2, F1-4 and F1-7): patterns of stretches on
//! every side of the test blocks, the generated blocks and the block maker's blocks, each cut
//! checked by `cut_and_check`; a sample in the default suite, the whole sweeps ignored and run
//! once in release.

use super::*;
use crate::simulation::parcels::blocks::{OVERLAY_SHIFT_BOUND_UM, RoadBlocks};
use crate::simulation::parcels::book::free_parcel_key;
use crate::simulation::parcels::check::frontage_flags;
use crate::simulation::parcels::fixtures::{RECORDED_INDUSTRY, RawBlock, generated_key};
use crate::simulation::parcels::generate::{Rng, generated_block};
use crate::simulation::parcels::geom::{dot, len2, sub};
use crate::simulation::parcels::types::BuiltParcel;
use rayon::prelude::*;

// A run of one cut: its side, where it starts and ends along it.
type Run = (usize, i64, i64);

/// A pattern: for a side's index and length, its stretches `(start, end, cut index)`.
pub(super) type Pattern = fn(usize, i64) -> Vec<(i64, i64, usize)>;

/// The sweeps: a name and a pattern, each cut index naming [`CUT_USES`]' land use.
pub(super) const PATTERNS: [(&str, Pattern); 13] = [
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
pub(super) fn zoning_by(block: &RoadBlock, pattern: Pattern) -> BlockZoning {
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
pub(super) struct Beyond {
    pub(super) on_unzoned: u64,
    pub(super) slid: u64,
    pub(super) other_run: u64,
    pub(super) strips_mm: f64,
    pub(super) box_mm: f64,
    pub(super) slid_mm: f64,
    pub(super) other_run_mm: f64,
    /// Runs (zoned stretches of one cut) that no free parcel of their cut fronts on, by kind
    /// (round F1d): the cut's land could not be made; the run shorter than the cut's `W`; the
    /// cut's land all taken; the cut's land too small for a parcel; the cut gave parcels
    /// elsewhere in the block but none on this run.
    pub(super) empty_runs: [u64; 5],
}

impl Beyond {
    pub(super) fn add(&mut self, o: &Beyond) {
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
    pub(super) fn line(&self) -> String {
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
pub(super) fn with_a_third_built(block: &RoadBlock, cut: &FrontageCut) -> RoadBlock {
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
pub(super) fn sweep(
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

/// The test blocks, those the split accepts, as closed blocks at the origin.
pub(super) fn test_blocks() -> Vec<RoadBlock> {
    test_road_blocks().into_iter().map(|(_, b)| b).collect()
}

/// `count` generated blocks of section 13, item 3 (seed 13), as closed blocks at the origin.
pub(super) fn generated(count: u64) -> Vec<RoadBlock> {
    (0..count)
        .filter_map(|case| {
            let raw: RawBlock = generated_block(&mut Rng::for_case(13, case))?;
            Some(closed_at(&raw.to_block(generated_key()).ok()?, [0, 0]))
        })
        .collect()
}

/// The block maker's blocks of the layouts, and of the city and Kuopio when their variables
/// are set (`game_block_sets`).
pub(super) fn game_blocks() -> Vec<(String, RoadBlocks)> {
    crate::simulation::parcels::blocks::tests::reach::game_block_sets()
}

// The default suite's sample (bars F1-2, F1-4): every 20th test block, two patterns and a
// rezoning, the checks clean.
#[test]
fn a_sample_of_the_sweeps_is_clean() {
    let blocks: Vec<RoadBlock> = test_blocks().into_iter().step_by(20).collect();
    let pick = |name: &str| PATTERNS.iter().copied().find(|p| p.0 == name).unwrap();
    let alternate = pick("alternate sides, houses and shops");
    let (t, b) = sweep("sample of the test blocks", &blocks, &[alternate], &[]);
    assert_eq!(t.faults(), 0, "{}", t.line());
    assert_eq!(b.on_unzoned, 0);
    let tenths = pick("ends at every tenth of a side, cuts in turn");
    let (t, _) = sweep("sample of the test blocks", &blocks, &[tenths], &[]);
    assert_eq!(t.faults(), 0, "{}", t.line());
    assert!(t.parcels[..4].iter().all(|&p| p > 0), "{}", t.line());
    assert!(t.shift_um <= OVERLAY_SHIFT_BOUND_UM, "{}", t.line());
    let (t, b) = sweep("sample of the test blocks", &blocks, &[], &[alternate]);
    assert_eq!(t.faults(), 0, "{}", t.line());
    assert_eq!(b.on_unzoned, 0);
}

// The zonings of `PARCEL-86`'s sweeps: apartments alone, with houses on alternate sides and on
// the quarters of every side, and among all five cuts.
fn apartment_patterns() -> [(&'static str, Pattern); 4] {
    let pick = |name: &str| PATTERNS.iter().copied().find(|p| p.0 == name).unwrap();
    [
        ("apartments on every side", |_, l| vec![(0, l, 4)]),
        pick("alternate sides, houses and apartments"),
        pick("houses and apartments in turn on the quarters of every side"),
        pick("ends at every fifth of a side, five cuts in turn"),
    ]
}

/// The sweeps of [`houses_and_apartments_share_a_block`] on the game's own blocks: the block
/// maker's layouts with the town with bends, and the benchmark city's when `PARCEL_CITY_ROADS`
/// names the file of its roads.
#[test]
#[ignore = "PARCEL-86's sweep of the game's blocks; PARCEL_CITY_ROADS names the benchmark city's roads"]
fn houses_and_apartments_share_the_games_blocks() {
    let all = apartment_patterns();
    for (name, made) in game_blocks() {
        let (t, b) = sweep(&name, &made.blocks, &all, &all);
        assert_eq!(t.faults(), 0, "{name}: {}", t.line());
        assert_eq!(b.on_unzoned, 0, "{name}: {}", b.line());
    }
}

/// Two strips cuts in one block (`PARCEL-86`, `docs/parcels.md` section 20.34): on every test
/// block, houses and apartments on alternate sides, in turn on the quarters of every side and
/// with the other three cuts, from nothing and with every third house parcel built before the
/// block is zoned again: both checks clean, no two cuts share area and no free parcel shares
/// area with a built one (a built parcel in the houses' claim is built land to the apartments'
/// rows too). Then with a third of the parcels of both cuts built, no other house parcel changes
/// and few of the apartments' do.
#[test]
fn houses_and_apartments_share_a_block() {
    let blocks = test_blocks();
    let all = apartment_patterns();
    let [_, alternate, quarters, _] = all;
    let (t, b) = sweep("the test blocks", &blocks, &all, &all);
    assert_eq!(t.faults(), 0, "{}", t.line());
    assert_eq!(b.on_unzoned, 0, "{}", b.line());
    assert!(t.parcels.iter().all(|&p| p > 0), "{}", t.line());
    // a third of the free parcels built: the houses' others stay as they are; the apartments'
    // stay but for the parcels of a region (section 9: the strips shortened by the houses' land
    // are cut from the region's own shape, which a building in the region changes)
    let moved = [alternate, quarters].map(|(_, pattern)| {
        let mut by = [0usize; CUT_USES.len()];
        for block in &blocks {
            let z = zoning_by(block, pattern);
            let Some(cut) = cut_block(block, &z) else { continue };
            let free = &cut.parcels[..cut.free as usize];
            let after = cut_block(&with_a_third_built(block, &cut), &z).unwrap();
            let kept = &after.parcels[..after.free as usize];
            for (i, p) in free.iter().enumerate().filter(|(i, _)| i % 3 != 0) {
                let stands = kept.iter().any(|q| q.polygon == p.polygon);
                by[cut_index(cut.cut_of(i).unwrap())] += usize::from(!stands);
            }
        }
        (by[0], by[4])
    });
    assert_eq!(moved, [(0, 17), (0, 5)], "free parcels of houses and of apartments that changed");
}

// Bar F1-4 on the block of the worked examples: a stretch inside each side, of each cut; no
// parcel fronts on unzoned curb, and none lies beyond the perpendicular to the curb at its
// stretch's ends by more than the lattice rounding (2 mm): the strips end at standing walls
// square to the curb, the box split's reach ends square.
#[test]
fn only_the_marked_stretch_is_parcelled() {
    let block = closed_at(&rounded_block(160_000, 120_000), [0, 0]);
    // sides west, south, north, east
    let z = zoning(
        4,
        &[
            (0, 10_000, 90_000, LineValue::Land(CUT_USES[3])),
            (1, 30_000, 100_000, LineValue::Land(CUT_USES[0])),
            (2, 40_000, 120_000, LineValue::Land(CUT_USES[1])),
            (3, 20_000, 80_000, LineValue::Land(CUT_USES[2])),
        ],
    );
    let mut t = Tally::default();
    let cut = cut_and_check(&block, &z, &mut t).unwrap();
    assert_eq!(t.faults(), 0, "{}", t.line());
    assert!(t.parcels[..4].iter().all(|&p| p > 0), "{}", t.line());
    let b = beyond(&block, &z, &cut);
    assert_eq!(b.on_unzoned, 0);
    assert!(b.strips_mm <= 2.0 && b.box_mm <= 2.0, "{b:?}");
}

// Bar F1-7: the same blocks cut on one worker and on eight, in two orders, give the same
// parcels and keys; an outline turned, reversed and its sides relabelled gives the same cut.
#[test]
fn the_cut_does_not_depend_on_order_workers_or_writing() {
    let blocks: Vec<RoadBlock> = test_blocks().into_iter().step_by(25).collect();
    let pattern = PATTERNS[8].1;
    let cut_all = |threads: usize, reversed: bool| {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        let mut order: Vec<usize> = (0..blocks.len()).collect();
        if reversed {
            order.reverse();
        }
        let mut cuts: Vec<(usize, Option<FrontageCut>)> = pool.install(|| {
            (order.par_iter())
                .map(|&i| (i, cut_block(&blocks[i], &zoning_by(&blocks[i], pattern))))
                .collect()
        });
        cuts.sort_by_key(|c| c.0);
        cuts
    };
    let one = cut_all(1, false);
    assert_eq!(one, cut_all(8, true));
    let keys = |block: &RoadBlock, cut: &FrontageCut| -> Vec<u64> {
        (cut.parcels[..cut.free as usize].iter())
            .map(|p| free_parcel_key(block.input.key, &p.polygon))
            .collect()
    };
    for (i, block) in blocks.iter().enumerate() {
        let z = zoning_by(block, pattern);
        let Some(cut) = &one[i].1 else {
            continue;
        };
        for variant in rewritten(&block.input) {
            let other = RoadBlock {
                input: variant,
                ..block.clone()
            };
            let again = cut_block(&other, &z).expect("the same cut");
            assert_eq!(&again, cut);
            assert_eq!(keys(&other, &again), keys(block, cut));
        }
    }
}

// The input written three other ways: turned to start at another vertex; turned and written
// clockwise; and with its sides listed in reverse order.
fn rewritten(input: &BlockInput) -> Vec<BlockInput> {
    let n = input.outline.len();
    let turn = |k: usize| {
        let mut x = input.clone();
        x.outline.rotate_left(k);
        x.edge_kind.rotate_left(k);
        x.edge_side.rotate_left(k);
        x
    };
    let turned = turn(n / 3);
    let mut reversed = turn(n / 2);
    // clockwise: vertex i becomes vertex n - 1 - i, edge j edge n - 2 - j, and each side's
    // keys change places
    reversed.outline.reverse();
    let kinds = reversed.edge_kind.clone();
    let sides = reversed.edge_side.clone();
    for j in 0..n {
        reversed.edge_kind[j] = kinds[(2 * n - 2 - j) % n];
        reversed.edge_side[j] = sides[(2 * n - 2 - j) % n];
    }
    for s in &mut reversed.sides {
        std::mem::swap(&mut s.start_key, &mut s.end_key);
    }
    let mut relabelled = input.clone();
    let count = relabelled.sides.len() as u32;
    relabelled.sides.reverse();
    for s in &mut relabelled.edge_side {
        if *s != NO_SIDE {
            *s = count - 1 - *s;
        }
    }
    vec![turned, reversed, relabelled]
}

// The full sweeps of section 20.12 (bar F1-2), in release: the test blocks, the generated
// blocks, the block maker's layouts (with the town with bends), and the benchmark city and the
// Kuopio reference save when `PARCEL_CITY_ROADS` and `PARCEL_KUOPIO` are set.
#[test]
#[ignore = "the full sweeps; run once in release"]
fn the_sweeps_of_section_20_12() {
    let rezone = [PATTERNS[3], PATTERNS[6], PATTERNS[8]];
    let mut sets: Vec<(String, Vec<RoadBlock>)> = vec![
        ("the 299 test blocks".to_string(), test_blocks()),
        ("1,000 generated blocks".to_string(), generated(1_000)),
    ];
    sets.extend(game_blocks().into_iter().map(|(n, b)| (n, b.blocks)));
    let (mut all, mut far) = (Tally::default(), Beyond::default());
    let mut game = Beyond::default();
    for (k, (name, blocks)) in sets.iter().enumerate() {
        let (t, b) = sweep(name, blocks, &PATTERNS, &rezone);
        all.add(&t);
        far.add(&b);
        // the game's own sets: the layouts, the town with bends, the city and Kuopio
        if k >= 2 {
            game.add(&b);
        }
    }
    eprintln!("F1_SWEEP all: {} | {}", all.line(), far.line());
    eprintln!("F1_SWEEP the game's sets: {}", game.line());
    // bar F1d-2: on the game's sets no parcel lies past its stretch's end outside its cut's land
    // of step 2 (the strips' claim with its mitred caps, the box split's reach) and the strips'
    // slide at a sharp turn, by more than the lattice rounding
    assert!(game.strips_mm <= 2.0 && game.box_mm <= 2.0, "{}", game.line());
    assert_eq!(all.faults(), 0, "{}", all.line());
    assert!(all.shift_um <= OVERLAY_SHIFT_BOUND_UM, "{}", all.line());
    // bar F1c-4: curb no line of a parcel's cut zones is fronted on nowhere; (a) and (b) are
    // recorded in the lines above
    assert_eq!(far.on_unzoned, 0, "{}", far.line());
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
const GIVEN_WHOLE_WITH_A_THIRD_BUILT: [u64; 4] = [
    0x1d7c_1851_6d7c_5ccf,
    0x8557_aaee_4b18_1fb3,
    0x8c01_c0b3_091e_7234,
    0xf85d_9f91_68f9_059f,
];

#[test]
#[ignore = "the reach rule with built parcels on every set; run once in release"]
fn the_reach_rule_with_a_third_built() {
    use crate::simulation::parcels::blocks::split_blocks;
    use crate::simulation::parcels::types::Profile;
    let mut sets: Vec<(String, Vec<RoadBlock>)> = vec![("the 299 test blocks".to_string(), test_blocks())];
    sets.extend(game_blocks().into_iter().map(|(n, b)| (n, b.blocks)));
    let (mut all_partial, mut all_faults) = (0, 0);
    let mut given_whole: Vec<u64> = Vec::new();
    for (name, blocks) in &sets {
        let counts: Vec<([usize; 5], u64)> = crate::thread_pools::install(|| {
            (blocks.par_iter())
                .map(|block| {
                    let key = block.input.key;
                    let houses = zoning_by(block, |_, l| vec![(0, l, 0)]);
                    let Some(first) = cut_block(block, &houses) else {
                        return ([0; 5], key);
                    };
                    let with = with_a_third_built(block, &first);
                    let given = split_blocks(&with, &RECORDED_INDUSTRY);
                    let without = split_blocks(block, &RECORDED_INDUSTRY);
                    let whole = |g: &[Block], b: &RoadBlock| {
                        g.len() == 1 && g[0].outline() == Block::new(&b.input).unwrap().outline()
                    };
                    let failed = usize::from(whole(&given, &with) && !whole(&without, block));
                    let (mut partial, mut faults) = (0, 0);
                    for g in &given {
                        partial += (g.built().iter())
                            .filter(|b| !inside_land(g.outline(), &b.polygon))
                            .count();
                        let mut list = crate::simulation::parcels::split_block(g, &Profile::SHOPS);
                        list.extend(g.built().iter().map(Parcel::built));
                        let v = check_parcels(g, &Profile::SHOPS, &list);
                        if v.total() > 0 {
                            faults += 1;
                            eprintln!("F1_REACH_BUILT fault {:016x}: {v:?}", block.input.key);
                        }
                    }
                    ([with.input.built.len(), given.len(), partial, faults, failed], key)
                })
                .collect()
        });
        let sum = |k: usize| counts.iter().map(|c| c.0[k]).sum::<usize>();
        eprintln!(
            "F1_REACH_BUILT {name}, shops, {} built: {} blocks given, {} built parcels held in part, {} with a fault, {} blocks whose roots could not be made",
            sum(0),
            sum(1),
            sum(2),
            sum(3),
            sum(4)
        );
        all_partial += sum(2);
        all_faults += sum(3);
        given_whole.extend(counts.iter().filter(|c| c.0[4] > 0).map(|c| c.1));
    }
    given_whole.sort_unstable();
    assert_eq!((all_partial, all_faults), (0, 0));
    assert_eq!(given_whole, GIVEN_WHOLE_WITH_A_THIRD_BUILT, "{given_whole:016x?}");
}

// The smallest failing case of section 20.4's "no overlap between cuts" that round F1's sweeps
// found (bar F1b-1): a survey block zoned on the quarters of every side with four cuts. With the
// 2 mm seam of section 3.5 the overlay moved the crossing of the shops' land's rear with the
// seam's hull of a houses parcel's rear 2.3 mm along that rear, from (35049.7, 111017.8) onto
// the crossing with the parcel's own edge at (35052, 111018), and a shops parcel shared 50 mm2
// with the houses parcel. With the take-out seam no two cuts share area, and no part moved
// farther than the bound.
#[test]
fn two_cuts_share_area_on_one_survey_block() {
    let block = (test_blocks().into_iter())
        .find(|b| b.input.key == 0x253a_4ba9_5c1c_159f)
        .unwrap();
    let mut t = Tally::default();
    cut_and_check(&block, &zoning_by(&block, PATTERNS[7].1), &mut t);
    assert_eq!(t.faults(), 0, "{}", t.line());
    assert!(t.shift_um <= OVERLAY_SHIFT_BOUND_UM, "{}", t.line());
}


// Round F1c's two pinned blocks with a third built (bars F1c-1 and F1c-3): the test block whose
// rezoning on four cuts side by side shared area beside a kept built parcel in round F1b (a
// crossing on the built parcel's edge, rounded towards the houses parcel along that edge), now
// clean; and a test block whose hole no line clear of the built parcels cut, then cut with a
// divided built parcel joined whole to one piece, its roots holding every built parcel whole and
// the kernel's check clean (since round S1, fix E, the hole is land of one root).
#[test]
fn the_pinned_blocks_with_a_third_built() {
    use crate::simulation::parcels::blocks::split_blocks;
    use crate::simulation::parcels::types::Profile;
    let blocks = test_blocks();
    let find = |key: u64| blocks.iter().find(|b| b.input.key == key).unwrap();
    let houses = |b: &RoadBlock| {
        let z = zoning_by(b, |_, l| vec![(0, l, 0)]);
        with_a_third_built(b, &cut_block(b, &z).unwrap())
    };
    let shared = houses(find(0xcad6_2d0b_6816_680f));
    let mut t = Tally::default();
    cut_and_check(&shared, &zoning_by(&shared, PATTERNS[6].1), &mut t);
    assert_eq!(t.faults(), 0, "{}", t.line());
    let holed = find(0x2b24_3f64_0ef0_963c);
    let with = houses(holed);
    // since round S1 (fix E) the hole is thinner than industry's building depth: land of the
    // root, one root holding every built parcel whole
    let given = split_blocks(&with, &RECORDED_INDUSTRY);
    assert_eq!(given.len(), 1);
    for g in &given {
        assert!(g.built().iter().all(|b| inside_land(g.outline(), &b.polygon)));
        let mut list = crate::simulation::parcels::split_block(g, &Profile::SHOPS);
        list.extend(g.built().iter().map(Parcel::built));
        assert_eq!(check_parcels(g, &Profile::SHOPS, &list).total(), 0);
    }
}

// Round F1d's mended roots (bar F1d-1): four test blocks whose later cut's land F1c could not
// make, by cause: a root the rounding left as two vertices (`8a477bc155c95fe0`, city on three
// cuts side by side), a needle along the curb (`f7faeef7e50334ba`, the same), a needle with the
// curb beside it labelled a land edge, a street side in two runs (`ac2ed74b93f1ca86`, shops on
// three cuts side by side), and a side whose frontage the houses' claim cut in two with the land
// behind joining it (`8557aaee4b181fb3`, the same). Each cut now gives parcels, both checks clean.
#[test]
fn the_mended_roots_give_parcels() {
    let blocks = test_blocks();
    for (key, pattern) in [
        (0x8a47_7bc1_55c9_5fe0, 5),
        (0xf7fa_eef7_e503_34ba, 5),
        (0xac2e_d74b_93f1_ca86, 5),
        (0x8557_aaee_4b18_1fb3, 5),
    ] {
        let block = blocks.iter().find(|b| b.input.key == key).unwrap();
        let mut t = Tally::default();
        let cut = cut_and_check(block, &zoning_by(block, PATTERNS[pattern].1), &mut t).unwrap();
        assert_eq!(t.faults(), 0, "{key:016x}: {}", t.line());
        assert!(
            cut.cuts.iter().all(|r| !r.failed),
            "{key:016x}: {:?}",
            cut.cuts.iter().map(|r| r.no_parcels).collect::<Vec<_>>()
        );
    }
}

// The two test blocks the reach rule gave whole with a third built (bar F1d-4: the outcome
// recorded, F1c's options not taken): `8557aaee4b181fb3`, whose hole lies between two arms of
// one built parcel joined beyond the reach, and `8c01c0b3091e7234`, whose join at a parcel on a
// corner's curb return gives a ring that is not simple. Both were the hole cut's (section 3.6);
// a cut of them by frontage gave no parcels for that cut (`NoParcels::Failed`). Since round S1
// (fix E) both holes are thinner than industry's building depth and are land of the root, which
// is made: one root each, not the block whole.
#[test]
fn two_test_blocks_are_given_whole_with_a_third_built() {
    use crate::simulation::parcels::blocks::split_blocks;
    let blocks = test_blocks();
    for key in [0x8557_aaee_4b18_1fb3, 0x8c01_c0b3_091e_7234] {
        let block = blocks.iter().find(|b| b.input.key == key).unwrap();
        let houses = zoning_by(block, |_, l| vec![(0, l, 0)]);
        let with = with_a_third_built(block, &cut_block(block, &houses).unwrap());
        let given = split_blocks(&with, &RECORDED_INDUSTRY);
        let whole = Block::new(&with.input).unwrap();
        assert_eq!(given.len(), 1, "{key:016x}");
        assert_ne!(given[0].outline(), whole.outline(), "{key:016x}");
    }
}
