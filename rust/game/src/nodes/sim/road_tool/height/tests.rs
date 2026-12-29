// SPDX-License-Identifier: GPL-3.0-or-later

//! The segmentation table of `ROAD-112` plan section 4 and `ROAD-143`'s 1 m bridge rule, one test
//! per row, on analytic ground.

use super::*;

// A straight draft along +x from 0 to 100 m at z = 0.
fn straight() -> [Vector3; 2] {
    [Vector3::new(0.0, 0.0, 0.0), Vector3::new(100.0, 0.0, 0.0)]
}

// The half width of the sections the tests read: a 19 m road.
const HALF_WIDTH_M: f32 = 9.5;

// Dry ground off any road.
fn dry(height_m: f32) -> GroundSample {
    GroundSample {
        height_m,
        on_road: false,
        wet: false,
    }
}

// The ground of `profile(x)` (level across the draft) and a cover test answering `cover`.
fn segment(
    path: &[Vector3],
    heights: [f32; 2],
    ground: impl Fn(f32) -> f32,
    cover: bool,
) -> Result<Vec<DraftStroke>, &'static str> {
    segment_across(path, heights, |x, _| dry(ground(x)), cover)
}

// As `segment`, the ground read at each XZ point of the sections.
fn segment_across(
    path: &[Vector3],
    heights: [f32; 2],
    ground: impl Fn(f32, f32) -> GroundSample,
    cover: bool,
) -> Result<Vec<DraftStroke>, &'static str> {
    let mut out = Vec::new();
    segment_grade_line(path, heights, HALF_WIDTH_M, ground, |_| cover, |_, _| None, &mut out)
        .map(|()| out)
}

fn profiles(strokes: &[DraftStroke]) -> Vec<RoadProfile> {
    strokes.iter().map(|stroke| stroke.profile).collect()
}

// Consecutive strokes share their joint bit for bit, and the first and last points are the
// draft's ends at the grade line's end heights.
fn assert_chained(strokes: &[DraftStroke], path: &[Vector3], heights: [f32; 2]) {
    for pair in strokes.windows(2) {
        assert_eq!(pair[0].points.last(), pair[1].points.first(), "joint");
    }
    let (first, last) = (path[0], path[path.len() - 1]);
    assert_eq!(
        strokes[0].points[0],
        Vector3::new(first.x, heights[0], first.z)
    );
    assert_eq!(
        *strokes.last().unwrap().points.last().unwrap(),
        Vector3::new(last.x, heights[1], last.z)
    );
}

#[test]
fn a_grade_line_within_a_metre_of_the_ground_is_one_held_ground_stroke() {
    // Clearance between -0.9 and +0.9 m, changing sign twice.
    let ground = |x: f32| 0.9 * (x * std::f32::consts::PI / 50.0).sin();
    let strokes = segment(&straight(), [0.0, 0.0], ground, false).unwrap();
    assert_eq!(profiles(&strokes), [RoadProfile::HeldGround]);
    assert_eq!(
        strokes[0].points,
        [Vector3::new(0.0, 0.0, 0.0), Vector3::new(100.0, 0.0, 0.0)]
    );
}

#[test]
fn raised_ends_over_flat_ground_are_one_bridge_of_the_draft_itself() {
    for raise in [2.5, 5.0] {
        let strokes = segment(&straight(), [raise, raise], |_| 0.0, false).unwrap();
        assert_eq!(profiles(&strokes), [RoadProfile::Bridge]);
        assert_eq!(
            strokes[0].points,
            [
                Vector3::new(0.0, raise, 0.0),
                Vector3::new(100.0, raise, 0.0)
            ]
        );
    }
}

#[test]
fn a_bridge_runs_between_its_one_metre_points_with_crossings_interpolated() {
    // A valley 4 m deep between x = 30 and 70 under a level grade line at 0: the clearance
    // rises from 0 at x = 20 and falls back to 0 at x = 80, linearly, so it reaches 1.0 m at
    // x = 22.5 and 77.5 (`ROAD-143`; the landings at 20 and 80 before it).
    let ground = |x: f32| -((x - 20.0).clamp(0.0, 10.0) - (x - 70.0).clamp(0.0, 10.0)) * 0.4;
    let path = straight();
    let strokes = segment(&path, [0.0, 0.0], ground, false).unwrap();
    assert_eq!(
        profiles(&strokes),
        [
            RoadProfile::HeldGround,
            RoadProfile::Bridge,
            RoadProfile::HeldGround
        ]
    );
    let bridge = &strokes[1].points;
    assert!((bridge[0].x - 22.5).abs() < 1e-3, "end {}", bridge[0].x);
    assert!((bridge[bridge.len() - 1].x - 77.5).abs() < 1e-3);
    assert_chained(&strokes, &path, [0.0, 0.0]);
}

#[test]
fn a_run_below_the_ground_reaching_bore_cover_is_a_tunnel() {
    // A hill 12 m high between x = 40 and 60 over a level grade line at 0, its feet at knots
    // (x = 28 and 72): the crossings are the last and first knots on the ground.
    let ground = |x: f32| (x - 28.0).clamp(0.0, 12.0) - (x - 60.0).clamp(0.0, 12.0);
    let path = straight();
    let strokes = segment(&path, [0.0, 0.0], ground, true).unwrap();
    assert_eq!(
        profiles(&strokes),
        [
            RoadProfile::HeldGround,
            RoadProfile::Tunnel,
            RoadProfile::HeldGround
        ]
    );
    let tunnel = &strokes[1].points;
    assert!((tunnel[0].x - 28.0).abs() < 1e-3, "{}", tunnel[0].x);
    assert!((tunnel[tunnel.len() - 1].x - 72.0).abs() < 1e-3);
    assert_chained(&strokes, &path, [0.0, 0.0]);
}

#[test]
fn a_shallow_run_below_the_ground_without_cover_is_a_cut() {
    // 3 m below a low hill: no bore cover, within the 5 m band: one held ground road.
    let ground = |x: f32| ((x - 30.0).clamp(0.0, 10.0) - (x - 60.0).clamp(0.0, 10.0)) * 0.3;
    let strokes = segment(&straight(), [0.0, 0.0], ground, false).unwrap();
    assert_eq!(profiles(&strokes), [RoadProfile::HeldGround]);
    assert_eq!(strokes[0].points.len(), 2, "the draft's own points");
}

#[test]
fn a_deep_run_below_the_ground_without_cover_is_refused() {
    // 8 m below the hill and no knot with bore cover (a section too wide, say).
    let ground = |x: f32| ((x - 30.0).clamp(0.0, 10.0) - (x - 60.0).clamp(0.0, 10.0)) * 0.8;
    assert_eq!(
        segment(&straight(), [0.0, 0.0], ground, false),
        Err(CUT_TOO_DEEP_REASON)
    );
}

// The arc length of a point on `path`, within 0.1 mm of it.
fn station_of(path: &[Vector3], point: Vector3) -> f32 {
    let mut station = 0.0;
    for pair in path.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let run = (b.x - a.x).hypot(b.z - a.z);
        let t = ((point.x - a.x) * (b.x - a.x) + (point.z - a.z) * (b.z - a.z)) / (run * run);
        let on = (a.x + (b.x - a.x) * t, a.z + (b.z - a.z) * t);
        if (-1e-4..=1.0 + 1e-4).contains(&t) && (on.0 - point.x).hypot(on.1 - point.z) < 1e-4 {
            return station + run * t;
        }
        station += run;
    }
    panic!("{point:?} is not on the path");
}

#[test]
fn a_bridge_then_a_tunnel_join_through_held_ground_at_exact_heights() {
    // A grade line rising at 10 % along a bent draft, over a valley 6 m deep between 10 % and
    // 40 % of its length, rippled level ground, then a hill 14 m high between 60 % and 90 %.
    let path = [
        Vector3::new(0.0, 0.0, 0.0),
        Vector3::new(30.0, 0.0, 10.0),
        Vector3::new(70.0, 0.0, 10.0),
        Vector3::new(100.0, 0.0, 0.0),
    ];
    let length: f32 = path
        .windows(2)
        .map(|pair| (pair[1].x - pair[0].x).hypot(pair[1].z - pair[0].z))
        .sum();
    let heights = [0.0, length * 0.1];
    let bump = |u: f32| {
        let arch = |from: f32| ((u - from) * std::f32::consts::PI / 30.0).sin().max(0.0);
        if (10.0..40.0).contains(&u) {
            -6.0 * arch(10.0)
        } else if (60.0..90.0).contains(&u) {
            14.0 * arch(60.0)
        } else {
            // Level ground with a ripple of +-0.2 m: the clearance changes sign every 3 %.
            0.2 * (u * std::f32::consts::PI / 3.0).sin()
        }
    };
    let ground = |x: f32, z: f32| {
        let s = station_of(&path, Vector3::new(x, 0.0, z));
        0.1 * s + bump(s * 100.0 / length)
    };
    // The ground is read on the path only (`station_of`): a section of no width.
    let mut strokes = Vec::new();
    segment_grade_line(
        &path,
        heights,
        0.0,
        |x, z| dry(ground(x, z)),
        |_| true,
        |_, _| None,
        &mut strokes,
    )
    .unwrap();
    assert_eq!(
        profiles(&strokes),
        [
            RoadProfile::HeldGround,
            RoadProfile::Bridge,
            RoadProfile::HeldGround,
            RoadProfile::Tunnel,
            RoadProfile::HeldGround,
        ]
    );
    assert_chained(&strokes, &path, heights);
    // Every point stands on the grade line; the boundaries where the clearance crosses zero.
    let line = GradeLine::new(&path, heights);
    for point in strokes.iter().flat_map(|stroke| &stroke.points) {
        let s = station_of(&path, *point);
        assert!((point.y - line.height_at(s)).abs() < 1e-3, "{point:?}");
    }
    for (stroke, from, to) in [(1, 10.0, 40.0), (3, 60.0, 90.0)] {
        let points = &strokes[stroke].points;
        let at = |point: Vector3| station_of(&path, point) * 100.0 / length;
        // Within the ripple's half period and a lattice step of the feature: the bridge's end
        // is its 1.0 m point, the tunnel's the last sign change on the 4 m lattice.
        assert!((at(points[0]) - from).abs() <= 8.0, "{}", at(points[0]));
        assert!((at(points[points.len() - 1]) - to).abs() <= 8.0);
    }
    // The bends survive, each once, inside their runs.
    let all: Vec<_> = strokes
        .iter()
        .flat_map(|stroke| stroke.points.clone())
        .collect();
    for corner in &path[1..3] {
        let on = |p: &&Vector3| p.x == corner.x && p.z == corner.z;
        assert!(all.iter().filter(on).count() >= 1, "{corner:?}");
    }
}

// Ground interpolated linearly between `(x, height)` knots (constant beyond them).
fn table(knots: &'static [(f32, f32)]) -> impl Fn(f32) -> f32 {
    move |x| {
        let next = knots.partition_point(|&(at, _)| at <= x);
        match next {
            0 => knots[0].1,
            n if n == knots.len() => knots[n - 1].1,
            n => {
                let ((x0, h0), (x1, h1)) = (knots[n - 1], knots[n]);
                h0 + (h1 - h0) * (x - x0) / (x1 - x0)
            }
        }
    }
}

// A straight draft along +x from 0 to 100 m with path points every metre over 38-44 m, so the
// lattice reads the ground there at 1 m knots.
fn dense_path() -> Vec<Vector3> {
    let mut path = vec![Vector3::new(0.0, 0.0, 0.0)];
    path.extend((38..=44).map(|x| Vector3::new(x as f32, 0.0, 0.0)));
    path.push(Vector3::new(100.0, 0.0, 0.0));
    path
}

// Round I's short-run rule, row 1: a valley (a bridge), then the ground dipping and rising by
// 0.1 m, then a hill (a tunnel). The held run between them, 1.73 m from the bridge's 1.0 m point
// to the tunnel's crossing, has its middle below the ground: it joins the tunnel, as more of its
// approach. (`ROAD-143` moved the valley's side from 36-40 m to 38-40 m: the bridge ends at its
// 1.0 m point, 1.29 m before its landing.)
#[test]
fn a_short_held_run_below_the_ground_joins_the_tunnel_beside_it() {
    let ground = table(&[
        (8.0, 0.0),
        (12.0, -3.0),
        (38.0, -3.0),
        (40.0, 0.1),
        (41.0, -0.1),
        (42.0, 6.0),
        (68.0, 6.0),
        (72.0, 0.0),
    ]);
    let path = dense_path();
    let strokes = segment(&path, [0.0, 0.0], ground, true).unwrap();
    assert_eq!(
        profiles(&strokes),
        [
            RoadProfile::HeldGround,
            RoadProfile::Bridge,
            RoadProfile::Tunnel,
            RoadProfile::HeldGround
        ]
    );
    assert_chained(&strokes, &path, [0.0, 0.0]);
    // The bridge ends at its 1.0 m point (between the 1 m knots at 39 m, +1.45 m, and 40 m,
    // -0.1 m); the tunnel starts there.
    let end = 39.0 + 0.45 / 1.55;
    assert!((strokes[1].points.last().unwrap().x - end).abs() < 1e-3);
    assert_eq!(strokes[2].points[0], *strokes[1].points.last().unwrap());
}

// Row 2: the valley's side climbing to 0.6 m and 0.3 m under the grade line before the hill, so
// the short run between the bridge's 1.0 m point and the tunnel's crossing (1.22 m) has its middle
// above the ground: it joins the bridge, whose deck holds the grade line through it. (`ROAD-143`
// moved the fixture: the bridge's 1.0 m point leaves the short run here.)
#[test]
fn a_short_held_run_above_the_ground_joins_the_bridge_beside_it() {
    let ground = table(&[
        (8.0, 0.0),
        (12.0, -3.0),
        (38.0, -3.0),
        (39.0, -0.6),
        (40.0, -0.3),
        (41.0, 6.0),
        (68.0, 6.0),
        (72.0, 0.0),
    ]);
    let path = dense_path();
    let strokes = segment(&path, [0.0, 0.0], ground, true).unwrap();
    assert_eq!(
        profiles(&strokes),
        [
            RoadProfile::HeldGround,
            RoadProfile::Bridge,
            RoadProfile::Tunnel,
            RoadProfile::HeldGround
        ]
    );
    assert_chained(&strokes, &path, [0.0, 0.0]);
    // The tunnel starts at its own crossing (40 + 0.3 / 6.3 m): the bridge reaches it.
    let portal_side = 40.0 + 0.3 / 6.3;
    assert!((strokes[2].points[0].x - portal_side).abs() < 1e-3);
    for stroke in &strokes {
        assert!(stroke_length(stroke) >= 2.0, "{stroke:?}");
    }
}

// Row 3: a short held run at the draft's start, before a bridge (no structure before it): it
// joins the bridge after it, so the bridge starts at the draft's start.
#[test]
fn a_short_held_run_at_an_end_joins_its_one_neighbour() {
    let ground = table(&[(0.0, 0.3), (1.0, -3.0), (60.0, -3.0), (64.0, 0.0)]);
    let path = [
        Vector3::new(0.0, 0.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
        Vector3::new(100.0, 0.0, 0.0),
    ];
    let strokes = segment(&path, [0.0, 0.0], ground, false).unwrap();
    assert_eq!(
        profiles(&strokes),
        [RoadProfile::Bridge, RoadProfile::HeldGround]
    );
    assert_eq!(strokes[0].points[0], Vector3::new(0.0, 0.0, 0.0));
    assert_chained(&strokes, &path, [0.0, 0.0]);
}

// Row 4: a held run of 2 m or more between two structures stays a ground road of its own.
#[test]
fn a_held_run_of_the_minimum_length_stays() {
    // As row 1, with the dip and rise spread over 4 m knots: the held run is over 4 m long.
    let ground = table(&[
        (8.0, 0.0),
        (12.0, -3.0),
        (36.0, -3.0),
        (40.0, 0.1),
        (44.0, -0.1),
        (48.0, 6.0),
        (68.0, 6.0),
        (72.0, 0.0),
    ]);
    let strokes = segment(&straight(), [0.0, 0.0], ground, true).unwrap();
    assert_eq!(
        profiles(&strokes),
        [
            RoadProfile::HeldGround,
            RoadProfile::Bridge,
            RoadProfile::HeldGround,
            RoadProfile::Tunnel,
            RoadProfile::HeldGround
        ]
    );
    assert!(stroke_length(&strokes[2]) >= 2.0);
}

fn stroke_length(stroke: &DraftStroke) -> f32 {
    stroke
        .points
        .windows(2)
        .map(|pair| (pair[1].x - pair[0].x).hypot(pair[1].z - pair[0].z))
        .sum()
}

#[test]
fn segmentation_is_deterministic() {
    let ground = |x: f32| 0.07 * x + 3.0 * (x * 0.13).sin();
    let a = segment(&straight(), [1.5, 4.0], ground, true).unwrap();
    let b = segment(&straight(), [1.5, 4.0], ground, true).unwrap();
    assert_eq!(a, b);
}

#[test]
fn profile_codes_round_trip() {
    for profile in [
        RoadProfile::FollowGround,
        RoadProfile::HeldGround,
        RoadProfile::Bridge,
        RoadProfile::Tunnel,
    ] {
        assert_eq!(RoadProfile::from_code(profile.code()), Some(profile));
    }
    assert_eq!(RoadProfile::from_code(4), None);
    assert_eq!(RoadProfile::from_tunnel(true), RoadProfile::Tunnel);
    assert_eq!(RoadProfile::from_tunnel(false), RoadProfile::FollowGround);
}

// `ROAD-143`: a level grade line at 0 over ground `-clearance(x)`, the clearance linear between
// `(x, clearance)` knots placed on the 4 m lattice of `straight()`.
fn under(clearance: &'static [(f32, f32)]) -> impl Fn(f32) -> f32 {
    let clearance = table(clearance);
    move |x| -clearance(x)
}

// The bridges' `(start x, end x)` of a straight draft's strokes.
fn bridges(strokes: &[DraftStroke]) -> Vec<(f32, f32)> {
    strokes
        .iter()
        .filter(|stroke| stroke.profile == RoadProfile::Bridge)
        .map(|stroke| (stroke.points[0].x, stroke.points[stroke.points.len() - 1].x))
        .collect()
}

fn assert_ends(bridges: &[(f32, f32)], expected: &[(f32, f32)]) {
    assert_eq!(bridges.len(), expected.len(), "{bridges:?}");
    for (&(a0, a1), &(e0, e1)) in bridges.iter().zip(expected) {
        assert!(
            (a0 - e0).abs() < 1e-3 && (a1 - e1).abs() < 1e-3,
            "{bridges:?}"
        );
    }
}

// The reported entrance road: the centreline peaks 1.12 m above the ground, which falls across
// the section so its high edge stands about level with the road. No part of the section clears
// 1 m: one held ground stroke of the draft's own points (round H made all of it a bridge).
#[test]
fn a_road_whose_section_never_clears_a_metre_is_held_ground_on_fill() {
    let peak = |x: f32| 1.12 * (1.0 - (x - 50.0).abs() / 50.0);
    let ground = |x: f32, z: f32| dry(-peak(x) + 1.12 / HALF_WIDTH_M * z);
    let strokes = segment_across(&straight(), [0.0, 0.0], ground, false).unwrap();
    assert_eq!(profiles(&strokes), [RoadProfile::HeldGround]);
    assert_eq!(strokes[0].points, straight());
}

// A road wavering 0.8 to 1.4 m above the ground is fill (no knot reaches 1.5 m); 1.1 to 1.8 m is
// one bridge; a long run that peaks at 1.4 m is fill.
#[test]
fn low_runs_are_fill_and_a_bridge_needs_one_and_a_half_metres() {
    let waver = |mean: f32, swing: f32| {
        move |x: f32| -(mean + swing * (x * std::f32::consts::TAU / 20.0).sin())
    };
    let low = segment(&straight(), [0.0, 0.0], waver(1.1, 0.3), false).unwrap();
    assert_eq!(profiles(&low), [RoadProfile::HeldGround]);
    let high = segment(&straight(), [0.0, 0.0], waver(1.45, 0.35), false).unwrap();
    assert_eq!(profiles(&high), [RoadProfile::Bridge]);
    let plateau = under(&[(0.0, 0.0), (12.0, 1.4), (88.0, 1.4), (100.0, 0.0)]);
    let flat = segment(&straight(), [0.0, 0.0], plateau, false).unwrap();
    assert_eq!(profiles(&flat), [RoadProfile::HeldGround]);
}

// A run 6.2 m long between its 1.0 m points, peaking at 2 m: shorter than the 8 m shortest
// bridge, so fill.
#[test]
fn a_run_shorter_than_eight_metres_is_fill() {
    let ground = under(&[(40.0, 0.7), (44.0, 2.0), (48.0, 0.7)]);
    let strokes = segment(&straight(), [0.0, 0.0], ground, false).unwrap();
    assert_eq!(profiles(&strokes), [RoadProfile::HeldGround]);
}

// Two decks at 2 m with a dip to 0.5 m between them: a gap of 6.67 m between the 1.0 m points
// merges them; 10.67 m does not; nor does 6.67 m whose middle knot touches the ground.
#[test]
fn bridges_closer_than_eight_metres_merge_over_ground_clear_of_them() {
    let near = under(&[
        (4.0, 0.0),
        (8.0, 2.0),
        (40.0, 2.0),
        (44.0, 0.5),
        (48.0, 0.5),
        (52.0, 2.0),
        (88.0, 2.0),
        (92.0, 0.0),
    ]);
    let strokes = segment(&straight(), [0.0, 0.0], near, false).unwrap();
    assert_ends(&bridges(&strokes), &[(6.0, 90.0)]);
    assert_chained(&strokes, &straight(), [0.0, 0.0]);

    let far = under(&[
        (4.0, 0.0),
        (8.0, 2.0),
        (40.0, 2.0),
        (44.0, 0.5),
        (52.0, 0.5),
        (56.0, 2.0),
        (88.0, 2.0),
        (92.0, 0.0),
    ]);
    let strokes = segment(&straight(), [0.0, 0.0], far, false).unwrap();
    assert_ends(
        &bridges(&strokes),
        &[(6.0, 40.0 + 4.0 / 1.5), (52.0 + 4.0 / 3.0, 90.0)],
    );

    let touching = under(&[
        (4.0, 0.0),
        (8.0, 2.0),
        (40.0, 2.0),
        (44.0, 0.5),
        (48.0, 0.0),
        (52.0, 2.0),
        (88.0, 2.0),
        (92.0, 0.0),
    ]);
    let strokes = segment(&straight(), [0.0, 0.0], touching, false).unwrap();
    assert_ends(&bridges(&strokes), &[(6.0, 40.0 + 4.0 / 1.5), (50.0, 90.0)]);
}

// A ridge 2.5 m high under one edge (z 7.5 to 9.5 m) of a road 3 m above the ground: the section
// clears it by 0.5 m, so the road is fill. Raised to 6 m over a ridge 5.5 m high, the centreline
// stands above the 5 m held ground keeps to: a bridge.
#[test]
fn the_least_clearance_across_the_section_decides() {
    let ridge = |height_m: f32| {
        move |_: f32, z: f32| {
            dry(if (7.5..=9.5).contains(&z) {
                height_m
            } else {
                0.0
            })
        }
    };
    let low = segment_across(&straight(), [3.0, 3.0], ridge(2.5), false).unwrap();
    assert_eq!(profiles(&low), [RoadProfile::HeldGround]);
    let high = segment_across(&straight(), [6.0, 6.0], ridge(5.5), false).unwrap();
    assert_eq!(profiles(&high), [RoadProfile::Bridge]);
}

// A pond between x = 41 and 59 m with its bed 0.5 m under a road level with the shore: the wet
// knots span (water holds no fill), and the bridge ends at the last dry knots, 40 and 60 m.
#[test]
fn water_under_a_low_deck_is_spanned_to_the_last_dry_knots() {
    let pond = |x: f32| (41.0..=59.0).contains(&x);
    let ground = |x: f32, _: f32| GroundSample {
        height_m: if pond(x) { -0.5 } else { 0.0 },
        on_road: false,
        wet: pond(x),
    };
    let strokes = segment_across(&straight(), [0.0, 0.0], ground, false).unwrap();
    assert_eq!(
        profiles(&strokes),
        [
            RoadProfile::HeldGround,
            RoadProfile::Bridge,
            RoadProfile::HeldGround
        ]
    );
    assert_ends(&bridges(&strokes), &[(40.0, 60.0)]);
}

// A ramp falling at 15 % to the ground at x = 100 m, over a road from x = 88 m: its 1.0 m point
// (93.33 m) lies on the road, so the bridge ends at the last knot off it, 84 m, and the rest is
// held ground down to the road. Off the road it ends at its 1.0 m point.
#[test]
fn a_bridge_does_not_end_over_a_road() {
    let ramp = [15.0, 0.0];
    let ground = |road_from: f32| {
        move |x: f32, _: f32| GroundSample {
            height_m: 0.0,
            on_road: x >= road_from,
            wet: false,
        }
    };
    let strokes = segment_across(&straight(), ramp, ground(88.0), false).unwrap();
    assert_eq!(
        profiles(&strokes),
        [RoadProfile::Bridge, RoadProfile::HeldGround]
    );
    assert_ends(&bridges(&strokes), &[(0.0, 84.0)]);
    assert_chained(&strokes, &straight(), ramp);
    let off_road = segment_across(&straight(), ramp, ground(f32::INFINITY), false).unwrap();
    assert_ends(&bridges(&off_road), &[(0.0, 100.0 - 1.0 / 0.15)]);
}

// The rule reads every section point: two runs on ground varying across the draft agree bit for
// bit.
#[test]
fn sectioned_segmentation_is_deterministic() {
    let ground = |x: f32, z: f32| dry(0.07 * x + 3.0 * (x * 0.13).sin() + 0.1 * z);
    let a = segment_across(&straight(), [1.5, 4.0], ground, true).unwrap();
    let b = segment_across(&straight(), [1.5, 4.0], ground, true).unwrap();
    assert_eq!(a, b);
}
