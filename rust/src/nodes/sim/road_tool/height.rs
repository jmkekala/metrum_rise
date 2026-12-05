// SPDX-License-Identifier: GPL-3.0-or-later

//! A draft's heights and its automatic bridge/tunnel segmentation (`ROAD-112` round H, plan
//! section 4).
//!
//! A draft either follows the ground (both ends on it and straight grade off: one stroke of its
//! own points with [`RoadProfile::FollowGround`], today's solve bit for bit; the session sends
//! it as it sends any stroke) or takes the grade line between its two end heights over arc
//! length (a handle moved off the ground or straight grade on, round I). The grade line is cut
//! into strokes on the draft's 4 m tunnel lattice. At each knot it reads, over [`DraftGround`]
//! (a grounded carriageway, else the terrain), the centreline clearance `c` and the least
//! clearance `m` across the knot's level section (the roadbed's half width to either side, in
//! steps of at most 2 m), and whether the section meets visible water or a grounded carriageway.
//! `ROAD-143` (user, 2026-12-05): a bridge spans only where its section clears the ground by
//! 1 m; its approaches are fill.
//!
//! | Run | Stroke ([`RoadProfile`]) |
//! | --- | --- |
//! | span knots (`m >= 1.0`, or water under a deck above the bed, or `c > 5 m`) reaching `m >= 1.5` at a knot and at least 8 m long, or holding water or `c > 5 m`: between the 1.0 m points | `Bridge` |
//! | every other part above the ground (up to 5 m at the centreline) | `HeldGround`, on fill |
//! | `c` below -1.0 m somewhere: the whole run where `c < 0`, reaching bore cover | `Tunnel` |
//! | the same run reaching no bore cover, no deeper than 5 m | `HeldGround`, in a cut |
//! | the same run deeper than 5 m | refused, [`CUT_TOO_DEEP_REASON`] |
//!
//! Two span runs less than 8 m apart, with the section above the ground (`m > 0`) between them,
//! are one. A bridge does not end over a road: an inner end whose knots read a grounded
//! carriageway moves in to the run's nearest knot that does not, the part given up held ground
//! ([`bridge_runs`]). A bridge whose fill ends at a junction on a road ends where the fill can
//! climb from the junction's mouth to the bridge within the profile build's grade (`ROAD-145`,
//! [`landing_m`]), at the larger of its 1.0 m point and that landing; the mouth comes from
//! building the fill's junction once ([`stroke_end_mouth`]), only for a draft ending on a road
//! with a bridge before the fill. Consecutive held ground runs make one stroke of the draft's own points. A
//! held ground run shorter than the shortest stroke the checks accept (2 m) joins a neighbouring
//! structure (round I's short-run rule, [`segment_grade_line`]). The strokes are consecutive,
//! each starting at the point where the last ends, bit for bit, and commit as one batch (round F,
//! [`draft_batch`]): one undo step. The existing preparation, validation and commit judge each
//! stroke as they judge a stroke of its profile drawn alone.
//!
//! Cost: `O(draft length / 4 m x (section width / 2 m + 1))` ground and water reads (each
//! `O(pieces in the point's query cell)`), one cover test per below-ground run (`O(its knots x
//! section lattice x deck points)`), at most one landing probe per draft end on a road (one
//! excerpt build of a stroke of at most the fill plus 40 m, `O(its points + local excerpt
//! records)`), and the knots and returned strokes; it runs per draft change, never per tick.

use crate::nodes::sim::core::{RoadBatchRequest, RoadCommitRequest};
use crate::simulation::network::grade::{ROAD_GRADE_BUILT, ROAD_GRADE_MAX, ROAD_SOURCE_DELTA_MAX_M};
use crate::simulation::network::graph::{RegionGraph, RoadMedian, RoadParking};
use crate::simulation::network::road_edit::{
    DraftGround, PREVIEW_CLEARANCE_M, PREVIEW_MIN_ENDPOINT_SEGMENT_M, RoadProfile, StrokeMouth,
    stroke_end_mouth, tunnel_run_reaches_cover,
};
use crate::simulation::network::road_types::RoadAttributes;
use crate::simulation::network::roadbed::{RoadbedSystem, preview_candidate_roadbed_half_width_m};
use crate::simulation::network::types::EdgeClass;
use crate::simulation::terrain::TerrainSystem;
use crate::simulation::water::WaterSystem;
use godot::prelude::Vector3;

pub mod ground_marks;
pub mod handles;

/// The refusal of a draft whose grade line runs more than 5 m below the ground (the source
/// band, `grade::ROAD_SOURCE_DELTA_MAX_M`) where no knot reaches bore cover: neither a cut nor
/// a tunnel can hold it.
pub(crate) const CUT_TOO_DEEP_REASON: &str = "cut_too_deep";

// The grade line's lattice: the tunnel lattice's step (`road_edit::tunnel::TUNNEL_LATTICE_M`).
const GRADE_LATTICE_M: f32 = 4.0;
// Runs closer than this (metres along the draft) are one point: no stroke between them.
const RUN_EPSILON_M: f32 = 1e-3;
// The section's lattice step across a knot (`ROAD-143`): 2.7 cm of least clearance on the
// reported entrance road against a 0.5 m step.
const SECTION_STEP_M: f32 = 2.0;
// A span run reaching this least clearance at a knot can be a bridge (`ROAD-143` D2): a road
// clearing 1.0 to 1.5 m throughout is fill, not a string of low decks.
const BRIDGE_ENTER_M: f32 = 1.5;
// The shortest bridge and the longest ground gap two span runs merge across (`ROAD-143` D3):
// two lattice steps, the 8 m world unit.
const MIN_RUN_M: f32 = 8.0;
// How far past a bridge's end the landing probe's stroke runs on along the draft (`ROAD-145`),
// so its free far end (a road end, which reserves the cap's 1 m) leaves the junction its whole
// corner: the reach `roadbed::arm_edge_needed_m` runs an arm on past its end.
const LANDING_PROBE_REACH_M: f32 = 40.0;
// The grade a landing's fill climbs at (`ROAD-145`): the profile build's 33 % less the same third
// of a percentage point it keeps under the 1:3 maximum, so a fill exactly at its landing is not
// left to the `f32` rounding of a profile built to 33 % (at the bound itself a 2-ulp change of
// the joint's height decides the commit).
const LANDING_GRADE: f32 = ROAD_GRADE_BUILT - (ROAD_GRADE_MAX - ROAD_GRADE_BUILT);

/// One stroke of a segmented draft, in drawing order.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DraftStroke {
    /// The stroke's points: the draft's own between its run's ends, at the grade line's heights.
    pub(crate) points: Vec<Vector3>,
    /// How the stroke's heights are made.
    pub(crate) profile: RoadProfile,
}

/// The cross-section and options every stroke of a draft shares: what the commit needs beside
/// the points and the profile, and what sizes a tunnel run's section for its cover test.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DraftSection {
    /// Forward lanes.
    pub(crate) fwd_lanes: i32,
    /// Backward lanes.
    pub(crate) bkw_lanes: i32,
    /// Whether the strokes' ends snap to existing nodes (the joints between them included).
    pub(crate) snap_to_existing_roads: bool,
    /// The road tool's median (`ROAD-80`).
    pub(crate) median: Option<RoadMedian>,
    /// The road tool's kerbside parking (`PARK-05`).
    pub(crate) parking: RoadParking,
    /// The road type's attributes (`ROAD-101`).
    pub(crate) attributes: RoadAttributes,
}

impl DraftSection {
    fn lanes(self) -> (u8, u8) {
        let lanes = |count: i32| count.clamp(0, i32::from(u8::MAX)) as u8;
        (lanes(self.fwd_lanes), lanes(self.bkw_lanes))
    }
}

/// The strokes of a draft along `path` (the flattened guide; its `y` is not read) whose grade
/// line runs from `heights[0]` at its first point to `heights[1]` at its last (world heights),
/// on one terrain, graph, roadbed and water generation (the road tool's view): the grade line's
/// runs ([`segment_grade_line`]) over [`DraftGround`] and `water` across the wider of the
/// section's ground and bridge roadbeds, the tunnel runs' cover tested for the draft's
/// `section`. `Err` names the refusal.
pub(crate) fn segment_draft(
    path: &[Vector3],
    heights: [f32; 2],
    section: DraftSection,
    terrain: &TerrainSystem,
    graph: &RegionGraph,
    roadbed: &RoadbedSystem,
    water: &WaterSystem,
) -> Result<Vec<DraftStroke>, &'static str> {
    let ground = DraftGround::new(terrain, roadbed);
    let (fwd_lanes, bkw_lanes) = section.lanes();
    let half_width_m = [EdgeClass::Standard, EdgeClass::Bridge]
        .map(|class| {
            preview_candidate_roadbed_half_width_m(
                path,
                class,
                fwd_lanes,
                bkw_lanes,
                section.median,
                section.parking,
                section.attributes,
            )
        })
        .into_iter()
        .fold(0.0, f32::max);
    let mut strokes = Vec::new();
    segment_grade_line(
        path,
        heights,
        half_width_m,
        |x, z| {
            let (height_m, on_road) = ground.sample(x, z);
            GroundSample {
                height_m,
                on_road,
                wet: water.visible_water_at(x, z),
            }
        },
        |run| {
            tunnel_run_reaches_cover(
                run,
                section.lanes(),
                (section.median, section.parking, section.attributes),
                terrain,
                graph,
            )
        },
        |probe, end| {
            let (fwd_lanes, bkw_lanes) = section.lanes();
            stroke_end_mouth(
                probe,
                (
                    fwd_lanes,
                    bkw_lanes,
                    section.median,
                    section.parking,
                    section.attributes,
                ),
                section.snap_to_existing_roads,
                end,
                terrain,
                graph,
            )
        },
        &mut strokes,
    )?;
    Ok(strokes)
}

/// A draft's strokes as one batch request (round F's `AddRoadBatch`): drawing order, one undo
/// step, all or nothing.
pub(crate) fn draft_batch(strokes: Vec<DraftStroke>, section: DraftSection) -> RoadBatchRequest {
    RoadBatchRequest {
        strokes: strokes
            .into_iter()
            .map(|stroke| RoadCommitRequest {
                points: stroke.points,
                fwd_lanes: section.fwd_lanes,
                bkw_lanes: section.bkw_lanes,
                snap_to_existing_roads: section.snap_to_existing_roads,
                profile: stroke.profile,
                median: section.median,
                parking: section.parking,
                attributes: section.attributes,
                preview: None,
            })
            .collect(),
        preview: None,
    }
}

/// Sets `points`' heights to the grade line from `heights[0]` at the first point to
/// `heights[1]` at the last over horizontal arc length, exactly as [`segment_grade_line`] reads
/// it (the same sums in the same order), so a graded stroke request's points stand on the line
/// its segmentation cuts. `O(points)`, no allocation.
pub(crate) fn apply_grade_line(points: &mut [Vector3], heights: [f32; 2]) {
    let horizontal = |a: Vector3, b: Vector3| (b.x - a.x).hypot(b.z - a.z);
    let length_m: f32 = (1..points.len())
        .map(|index| horizontal(points[index - 1], points[index]))
        .fold(0.0, |length, run| length + run);
    let mut station = 0.0;
    for index in 0..points.len() {
        if index > 0 {
            station += horizontal(points[index - 1], points[index]);
        }
        points[index].y = grade_height(heights, station, length_m);
    }
}

// The grade line's height at arc length `s` of `length_m`: exactly the end heights at the ends.
fn grade_height(heights: [f32; 2], s: f32, length_m: f32) -> f32 {
    if s >= length_m {
        return heights[1];
    }
    heights[0] + (heights[1] - heights[0]) * (s / length_m)
}

// What a run of the grade line is before the cover test.
#[derive(Clone, Copy, Debug, PartialEq)]
enum RunKind {
    Above,
    Below,
}

/// What the segmentation reads under one XZ point of a knot's section.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GroundSample {
    /// The ground's height ([`DraftGround`]), metres.
    pub(crate) height_m: f32,
    /// Whether the height is a grounded carriageway's.
    pub(crate) on_road: bool,
    /// Whether visible authored water stands there.
    pub(crate) wet: bool,
}

// One knot of the grade line's lattice: arc length, plan position, the centreline clearance `c`,
// the least clearance `m` across the level section, and whether the section meets water or a
// grounded carriageway.
#[derive(Clone, Copy, Debug)]
struct Knot {
    s: f32,
    x: f32,
    z: f32,
    c: f32,
    m: f32,
    wet: bool,
    on_road: bool,
}

impl Knot {
    // Held ground cannot stand here (`ROAD-143` D4, D5): water under a deck above the bed, which
    // holds no fill, or a centreline above the 5 m the source band keeps a held grade line to.
    fn forces_span(self) -> bool {
        (self.wet && self.c > 0.0) || self.c > ROAD_SOURCE_DELTA_MAX_M
    }

    // A knot of a span run: its whole section clears the ground by 1.0 m, or it forces one.
    fn spans(self) -> bool {
        self.m >= PREVIEW_CLEARANCE_M || self.forces_span()
    }
}

/// Cuts the grade line from `heights[0]` at `path`'s first point to `heights[1]` at its last into
/// strokes (the module's table) into `out` (cleared first): `ground` reads an XZ point of a
/// knot's section, `half_width_m` to either side of the path, `reaches_cover` whether a
/// below-ground run's points reach bore cover, and `mouth` where a ground stroke of the given
/// points would meet the junction at its end (0 first point, 1 last; [`stroke_end_mouth`]), for
/// a bridge's landing ([`land_bridges`]). The strokes' points are `path`'s own between the
/// run ends, the first and last bit for bit, at the grade line's heights (the ends exactly
/// `heights`). A path shorter than one point or of zero length is one held ground stroke of
/// itself.
pub(crate) fn segment_grade_line(
    path: &[Vector3],
    heights: [f32; 2],
    half_width_m: f32,
    mut ground: impl FnMut(f32, f32) -> GroundSample,
    mut reaches_cover: impl FnMut(&[Vector3]) -> bool,
    mut mouth: impl FnMut(&[Vector3], usize) -> Option<StrokeMouth>,
    out: &mut Vec<DraftStroke>,
) -> Result<(), &'static str> {
    out.clear();
    let line = GradeLine::new(path, heights);
    if line.length_m <= RUN_EPSILON_M {
        out.push(DraftStroke {
            points: line.points(0.0, line.length_m),
            profile: RoadProfile::HeldGround,
        });
        return Ok(());
    }
    let knots = line.knots(&mut ground, half_width_m);
    // The runs as arc-length ranges, held ground ones joined, then their points.
    let mut runs: Vec<(f32, f32, RoadProfile)> = Vec::new();
    let mut push = |from_m: f32, to_m: f32, profile: RoadProfile| match runs.last_mut() {
        Some(last) if profile == RoadProfile::HeldGround && last.2 == RoadProfile::HeldGround => {
            last.1 = to_m;
        }
        _ => runs.push((from_m, to_m, profile)),
    };
    let mut structures = structure_runs(&knots, line.length_m);
    land_bridges(&mut structures, &knots, &line, &mut mouth);
    let mut cursor_m = 0.0;
    for (start_m, end_m, kind, least_m) in structures {
        if start_m - cursor_m > RUN_EPSILON_M {
            push(cursor_m, start_m, RoadProfile::HeldGround);
        }
        let profile = match kind {
            RunKind::Above => RoadProfile::Bridge,
            RunKind::Below if reaches_cover(&line.points(start_m, end_m)) => RoadProfile::Tunnel,
            RunKind::Below if least_m >= -ROAD_SOURCE_DELTA_MAX_M => RoadProfile::HeldGround,
            RunKind::Below => return Err(CUT_TOO_DEEP_REASON),
        };
        push(start_m, end_m, profile);
        cursor_m = end_m;
    }
    if line.length_m - cursor_m > RUN_EPSILON_M {
        push(cursor_m, line.length_m, RoadProfile::HeldGround);
    }
    absorb_short_held_runs(&mut runs, |s| line.height_at(s) - ground_at(&line, &mut ground, s));
    out.extend(runs.into_iter().map(|(from_m, to_m, profile)| DraftStroke {
        points: line.points(from_m, to_m),
        profile,
    }));
    Ok(())
}

// The short-run rule (round I): a held ground run shorter than the shortest stroke the checks
// accept (`PREVIEW_MIN_ENDPOINT_SEGMENT_M`, 2 m, `too_short`) cannot be a stroke of its own, so it
// joins a neighbouring structure run, which holds the authored heights exactly (a bridge's deck,
// a tunnel stroke's approach) and so keeps the grade line through it. Of its neighbours it joins
// the one on its side of the ground: a bridge when the grade line at the run's middle stands on or
// above the ground (`clearance(s) >= 0`), a tunnel (as more of its open approach) when below;
// when neither neighbour is of that class, the one before it, else the one after. A run with no
// structure beside it (a draft of one held run) stays. `O(runs)` plus one ground query per short
// run.
fn absorb_short_held_runs(
    runs: &mut Vec<(f32, f32, RoadProfile)>,
    mut clearance: impl FnMut(f32) -> f32,
) {
    let mut index = 0;
    while index < runs.len() {
        let (from_m, to_m, profile) = runs[index];
        if profile != RoadProfile::HeldGround || to_m - from_m >= PREVIEW_MIN_ENDPOINT_SEGMENT_M {
            index += 1;
            continue;
        }
        let before = index.checked_sub(1);
        let after = (index + 1 < runs.len()).then_some(index + 1);
        let wanted = if clearance((from_m + to_m) * 0.5) >= 0.0 {
            RoadProfile::Bridge
        } else {
            RoadProfile::Tunnel
        };
        let matches = |neighbour: Option<usize>| neighbour.filter(|&n| runs[n].2 == wanted);
        let Some(target) = matches(before).or(matches(after)).or(before).or(after) else {
            index += 1;
            continue;
        };
        // Held runs are joined when pushed, so both neighbours are structures.
        if target < index {
            runs[target].1 = to_m;
        } else {
            runs[target].0 = from_m;
        }
        runs.remove(index);
    }
}

// The ground under the grade line at arc length `s`.
fn ground_at(line: &GradeLine, ground: &mut impl FnMut(f32, f32) -> GroundSample, s: f32) -> f32 {
    let point = line.point_at(s);
    ground(point.x, point.z).height_m
}

// The structure runs of the knots in order, `(start_m, end_m, kind, least clearance)`: the
// bridges ([`bridge_runs`]) and the below-ground runs ([`below_runs`]), which never overlap (a
// bridge's knots all stand above the ground, and its end lies before the crossing into the
// ground: `m <= c` along the section).
fn structure_runs(knots: &[Knot], length_m: f32) -> Vec<(f32, f32, RunKind, f32)> {
    let mut runs: Vec<_> = bridge_runs(knots, length_m)
        .map(|(start_m, end_m)| (start_m, end_m, RunKind::Above, f32::INFINITY))
        .collect();
    runs.extend(below_runs(knots, length_m));
    runs.sort_by(|a, b| a.0.total_cmp(&b.0));
    runs
}

// Each maximal run of knots with `c < 0` reaching below -1.0 m somewhere, from the crossing
// before its first knot (the draft's start for the first knot) to the crossing after its last
// (its end), with its least clearance. Crossings interpolate `c` linearly between the two knots
// around them.
fn below_runs(knots: &[Knot], length_m: f32) -> impl Iterator<Item = (f32, f32, RunKind, f32)> {
    maximal_runs(knots, |knot| knot.c < 0.0).filter_map(move |(first, last)| {
        let run = &knots[first..=last];
        if !run.iter().any(|knot| knot.c < -PREVIEW_CLEARANCE_M) {
            return None;
        }
        let start_m = if first == 0 {
            0.0
        } else {
            crossing_m(knots[first - 1], knots[first])
        };
        let end_m = if last + 1 == knots.len() {
            length_m
        } else {
            crossing_m(knots[last], knots[last + 1])
        };
        let least_m = run.iter().map(|knot| knot.c).fold(f32::INFINITY, f32::min);
        Some((start_m, end_m, RunKind::Below, least_m))
    })
}

// The `(first, last)` knot indices of each maximal run of knots that `inside` holds for.
fn maximal_runs(
    knots: &[Knot],
    inside: impl Fn(&Knot) -> bool,
) -> impl Iterator<Item = (usize, usize)> {
    let mut first = 0;
    std::iter::from_fn(move || {
        while first < knots.len() && !inside(&knots[first]) {
            first += 1;
        }
        if first == knots.len() {
            return None;
        }
        let mut last = first;
        while last + 1 < knots.len() && inside(&knots[last + 1]) {
            last += 1;
        }
        let run = (first, last);
        first = last + 1;
        Some(run)
    })
}

// A span run: its first and last knots and its ends along the draft.
#[derive(Clone, Copy, Debug)]
struct SpanRun {
    first: usize,
    last: usize,
    start_m: f32,
    end_m: f32,
}

// The bridges of the knots (`ROAD-143`, the module's table), as `(start_m, end_m)` in order:
// 1. each maximal run of span knots ([`Knot::spans`]), from where `m` crosses 1.0 m before its
//    first knot to where it crosses back after its last (linear between knots); an end whose
//    outermost knot spans only because it is forced ([`Knot::forces_span`]) stands at the
//    neighbouring ground knot, or where `c` crosses 0 when that knot is below the ground; a run
//    touching the draft's end ends there;
// 2. two runs less than 8 m apart merge when every knot between them has `m > 0`;
// 3. a run is a bridge when it holds a forced knot, or reaches `m >= 1.5 m` at a knot and is at
//    least 8 m long;
// 4. a bridge's inner end over a road (its two knots around the end, either reading a grounded
//    carriageway) moves in to the run's nearest knot that reads none, unless the part given up
//    holds a forced knot or no knot is off the road; the trimmed run must still be a bridge by
//    rule 3, else all of it is ground.
// `O(knots)`; the runs are collected once per draft.
fn bridge_runs(knots: &[Knot], length_m: f32) -> impl Iterator<Item = (f32, f32)> {
    let mut runs: Vec<SpanRun> = Vec::new();
    for (first, last) in maximal_runs(knots, |knot| knot.spans()) {
        let start_m = if first == 0 {
            0.0
        } else {
            span_end_m(knots[first], knots[first - 1])
        };
        let end_m = if last + 1 == knots.len() {
            length_m
        } else {
            span_end_m(knots[last], knots[last + 1])
        };
        let run = SpanRun {
            first,
            last,
            start_m,
            end_m,
        };
        match runs.last_mut() {
            Some(before)
                if run.start_m - before.end_m < MIN_RUN_M
                    && knots[before.last + 1..first]
                        .iter()
                        .all(|knot| knot.m > 0.0) =>
            {
                before.last = last;
                before.end_m = end_m;
            }
            _ => runs.push(run),
        }
    }
    runs.into_iter().filter_map(move |run| {
        if !is_bridge(knots, run) {
            return None;
        }
        let trimmed = off_roads(knots, run);
        is_bridge(knots, trimmed).then_some((trimmed.start_m, trimmed.end_m))
    })
}

// Rule 3: a forced knot, or `m >= 1.5 m` at a knot over at least 8 m.
fn is_bridge(knots: &[Knot], run: SpanRun) -> bool {
    let span = &knots[run.first..=run.last];
    span.iter().any(|knot| knot.forces_span())
        || (run.end_m - run.start_m >= MIN_RUN_M
            && span.iter().any(|knot| knot.m >= BRIDGE_ENTER_M))
}

// Rule 4 at both inner ends of `run`.
fn off_roads(knots: &[Knot], mut run: SpanRun) -> SpanRun {
    let inside = run.first..=run.last;
    if run.first > 0 && (knots[run.first - 1].on_road || knots[run.first].on_road) {
        let kept = inside.clone().find(|&index| !knots[index].on_road);
        if let Some(kept) = kept.filter(|&kept| !gives_up_forced(&knots[run.first..kept])) {
            run.first = kept;
            run.start_m = knots[kept].s;
        }
    }
    if run.last + 1 < knots.len() && (knots[run.last + 1].on_road || knots[run.last].on_road) {
        let kept = inside.rev().find(|&index| !knots[index].on_road);
        if let Some(kept) = kept.filter(|&kept| !gives_up_forced(&knots[kept + 1..=run.last])) {
            run.last = kept;
            run.end_m = knots[kept].s;
        }
    }
    run
}

fn gives_up_forced(given_up: &[Knot]) -> bool {
    given_up.iter().any(|knot| knot.forces_span())
}

// The landing rule (`ROAD-145`) at both ends of the draft: where the structure run nearest an
// end is a bridge with held ground between it and that end, and the end's knot reads a grounded
// carriageway (the draft ends on a road, where its fill makes or joins a junction), the bridge
// ends no nearer the end than its landing ([`landing_m`]), from the mouth of a ground stroke
// along the fill and on along the draft for `LANDING_PROBE_REACH_M` past the bridge's end. The
// part given up is held ground, unless it holds a forced knot (the junction's refusal then
// stands); a bridge that is no longer one by rule 3 is ground. At most two `mouth` queries.
fn land_bridges(
    runs: &mut Vec<(f32, f32, RunKind, f32)>,
    knots: &[Knot],
    line: &GradeLine,
    mouth: &mut impl FnMut(&[Vector3], usize) -> Option<StrokeMouth>,
) {
    for end in [0, 1] {
        let index = if end == 0 {
            0
        } else {
            runs.len().wrapping_sub(1)
        };
        let Some(&(start_m, end_m, RunKind::Above, _)) = runs.get(index) else {
            continue;
        };
        let on_road = if end == 0 { knots.first() } else { knots.last() };
        let gap_m = if end == 0 {
            start_m
        } else {
            line.length_m - end_m
        };
        if gap_m <= RUN_EPSILON_M || !on_road.is_some_and(|knot| knot.on_road) {
            continue;
        }
        let probe = if end == 0 {
            line.points(0.0, (start_m + LANDING_PROBE_REACH_M).min(line.length_m))
        } else {
            line.points((end_m - LANDING_PROBE_REACH_M).max(0.0), line.length_m)
        };
        let Some(landing) = mouth(&probe, end)
            .and_then(|found| landing_m(line.heights, line.length_m, end, found))
        else {
            continue;
        };
        if gap_m >= landing {
            continue;
        }
        let (from_m, to_m) = if end == 0 {
            (landing, end_m)
        } else {
            (start_m, line.length_m - landing)
        };
        let given_up = |knot: &&Knot| {
            if end == 0 {
                knot.s > start_m && knot.s < from_m
            } else {
                knot.s > to_m && knot.s < end_m
            }
        };
        if knots.iter().filter(given_up).any(|knot| knot.forces_span()) {
            continue;
        }
        let kept = || knots.iter().filter(|knot| knot.s >= from_m && knot.s <= to_m);
        let bridge = kept().any(|knot| knot.forces_span())
            || (to_m - from_m >= MIN_RUN_M && kept().any(|knot| knot.m >= BRIDGE_ENTER_M));
        if bridge {
            runs[index].0 = from_m;
            runs[index].1 = to_m;
        } else {
            runs.remove(index);
        }
    }
}

// The least distance along the draft from its end `end` (0 first point, 1 last) at which a
// bridge may stand above a fill whose junction at that end has `mouth` (`ROAD-145`): the fill
// climbs from the mouth's height to the grade line within `LANDING_GRADE` (G, 32.7 %), so at
// distance `d`, with the grade line rising `g` per metre away from the end from height `h`,
// `h + g d - mouth height <= G (d - mouth station)`; on level ground that is
// `d >= m / (1 - g / G)`. No nearer than the mouth plus what the bridge's joint reserves of
// the fill (`roadbed::joint_reserve_m`), so the junction's arm reaches its mouth. `None` where
// the grade line itself is as steep as G away from the end. `O(1)`.
fn landing_m(
    line_heights: [f32; 2],
    length_m: f32,
    end: usize,
    mouth: StrokeMouth,
) -> Option<f32> {
    let height_m = line_heights[end];
    let grade = (line_heights[1 - end] - height_m) / length_m;
    (grade < LANDING_GRADE).then(|| {
        let climb_m = (LANDING_GRADE * mouth.station_m + height_m - mouth.height_m)
            / (LANDING_GRADE - grade);
        climb_m.max(mouth.station_m + mouth.reserve_m)
    })
}

// Where a span run ends between its outermost knot `inner` and the ground knot `outer` beside
// it: where `m` crosses 1.0 m; for a forced `inner` with `m` under 1.0 m, at `outer`, or where
// `c` crosses 0 when `outer` is below the ground.
fn span_end_m(inner: Knot, outer: Knot) -> f32 {
    if inner.m >= PREVIEW_CLEARANCE_M {
        crossing_at(outer.s, outer.m, inner.s, inner.m, PREVIEW_CLEARANCE_M)
    } else if outer.c < 0.0 {
        crossing_m(outer, inner)
    } else {
        outer.s
    }
}

// Where `c` crosses zero between two neighbouring knots of different sign (one may be zero).
fn crossing_m(a: Knot, b: Knot) -> f32 {
    crossing_at(a.s, a.c, b.s, b.c, 0.0)
}

// Where a value linear between `(a_s, a_v)` and `(b_s, b_v)` crosses `level` (between them).
fn crossing_at(a_s: f32, a_v: f32, b_s: f32, b_v: f32, level: f32) -> f32 {
    a_s + (b_s - a_s) * ((a_v - level) / (a_v - b_v))
}

// The grade line along a path: its points' arc lengths and the heights at its ends.
struct GradeLine<'a> {
    path: &'a [Vector3],
    // Arc length at each path point.
    stations: Vec<f32>,
    length_m: f32,
    heights: [f32; 2],
}

impl<'a> GradeLine<'a> {
    fn new(path: &'a [Vector3], heights: [f32; 2]) -> Self {
        let mut stations = Vec::with_capacity(path.len());
        let mut length_m = 0.0;
        for (index, point) in path.iter().enumerate() {
            if index > 0 {
                let before = path[index - 1];
                length_m += (point.x - before.x).hypot(point.z - before.z);
            }
            stations.push(length_m);
        }
        Self {
            path,
            stations,
            length_m,
            heights,
        }
    }

    // The grade line's height at arc length `s`: exactly the end heights at the ends.
    fn height_at(&self, s: f32) -> f32 {
        grade_height(self.heights, s, self.length_m)
    }

    // The lattice: each segment of the path in equal steps of at most 4 m, its end points
    // included once, each knot read across its section ([`Self::read_section`]).
    fn knots(
        &self,
        ground: &mut impl FnMut(f32, f32) -> GroundSample,
        half_width_m: f32,
    ) -> Vec<Knot> {
        let mut knots = Vec::new();
        let mut knot = |s: f32, x: f32, z: f32| {
            knots.push(Knot {
                s,
                x,
                z,
                c: 0.0,
                m: 0.0,
                wet: false,
                on_road: false,
            });
        };
        if let Some(first) = self.path.first() {
            knot(0.0, first.x, first.z);
        }
        for index in 1..self.path.len() {
            let (a, b) = (self.path[index - 1], self.path[index]);
            let (s0, s1) = (self.stations[index - 1], self.stations[index]);
            if s1 - s0 <= 0.0 {
                continue;
            }
            let steps = ((s1 - s0) / GRADE_LATTICE_M).ceil().max(1.0) as usize;
            for step in 1..steps {
                let t = step as f32 / steps as f32;
                knot(
                    s0 + (s1 - s0) * t,
                    a.x + (b.x - a.x) * t,
                    a.z + (b.z - a.z) * t,
                );
            }
            knot(s1, b.x, b.z);
        }
        for index in 0..knots.len() {
            let (before, after) = (
                knots[index.saturating_sub(1)],
                knots[(index + 1).min(knots.len() - 1)],
            );
            self.read_section(&mut knots[index], (before, after), half_width_m, ground);
        }
        knots
    }

    // A knot's clearances over `ground` across its level section (`ROAD-143`): perpendicular in
    // plan to the chord of its neighbours, from `-half_width_m` to `half_width_m` in equal steps
    // of at most `SECTION_STEP_M`, both edges and the centre (the knot itself, bit for bit)
    // among them; the centre alone for a zero chord or width. `O(half_width_m / step)` reads, no
    // allocation.
    fn read_section(
        &self,
        knot: &mut Knot,
        (before, after): (Knot, Knot),
        half_width_m: f32,
        ground: &mut impl FnMut(f32, f32) -> GroundSample,
    ) {
        let height_m = self.height_at(knot.s);
        let (dx, dz) = (after.x - before.x, after.z - before.z);
        let chord = dx.hypot(dz);
        let steps = if chord > 0.0 && half_width_m > 0.0 {
            (half_width_m / SECTION_STEP_M).ceil() as i32
        } else {
            0
        };
        let centre = ground(knot.x, knot.z);
        knot.c = height_m - centre.height_m;
        knot.m = knot.c;
        knot.wet = centre.wet;
        knot.on_road = centre.on_road;
        for step in (-steps..=steps).filter(|&step| step != 0) {
            let offset = half_width_m * step as f32 / steps as f32;
            let sample = ground(knot.x - dz / chord * offset, knot.z + dx / chord * offset);
            knot.m = knot.m.min(height_m - sample.height_m);
            knot.wet |= sample.wet;
            knot.on_road |= sample.on_road;
        }
    }

    // The path between arc lengths `from_m` and `to_m`: the point at each end and the path's
    // own points strictly between, at the grade line's heights. An end at the path's first or
    // last point is that point's XZ bit for bit.
    fn points(&self, from_m: f32, to_m: f32) -> Vec<Vector3> {
        let mut points = vec![self.point_at(from_m)];
        points.extend(
            self.path
                .iter()
                .zip(&self.stations)
                .filter(|&(_, &s)| s > from_m && s < to_m)
                .map(|(point, &s)| Vector3::new(point.x, self.height_at(s), point.z)),
        );
        if to_m > from_m || self.path.len() > 1 {
            points.push(self.point_at(to_m));
        }
        points
    }

    // The point at arc length `s` on the path, at the grade line's height.
    fn point_at(&self, s: f32) -> Vector3 {
        let last = self.path.len() - 1;
        if s <= 0.0 {
            let first = self.path[0];
            return Vector3::new(first.x, self.heights[0], first.z);
        }
        if s >= self.length_m {
            let end = self.path[last];
            return Vector3::new(end.x, self.heights[1], end.z);
        }
        // The segment holding `s`: the first point at or beyond it ends it.
        let index = self
            .stations
            .partition_point(|&station| station < s)
            .clamp(1, last);
        let (a, b) = (self.path[index - 1], self.path[index]);
        let (s0, s1) = (self.stations[index - 1], self.stations[index]);
        let t = if s1 > s0 { (s - s0) / (s1 - s0) } else { 0.0 };
        Vector3::new(
            a.x + (b.x - a.x) * t,
            self.height_at(s),
            a.z + (b.z - a.z) * t,
        )
    }
}

#[cfg(test)]
mod tests;
