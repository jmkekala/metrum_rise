// SPDX-License-Identifier: GPL-3.0-or-later

//! The thinning rule on its own (`docs/parcels.md` section 3.3).

use super::super::loops::thin_run;
use super::*;

fn thinned(points: &[Point], sag_mm: i64, gives_left: bool) -> Vec<Point> {
    let mut keep = Vec::new();
    thin_run(points, sag_mm, gives_left, true, &mut keep);
    keep.iter().map(|&i| points[i as usize]).collect()
}

// `count + 1` points of an arc of `radius` millimetres about the origin, counter-clockwise from
// angle 0 in steps of `step` radians.
fn arc(radius: f64, step: f64, count: u32) -> Vec<Point> {
    (0..=count)
        .map(|i| {
            let (sin, cos) = (f64::from(i) * step).sin_cos();
            [(radius * cos).round() as i64, (radius * sin).round() as i64]
        })
        .collect()
}

#[test]
fn a_straight_run_keeps_its_two_ends() {
    let run: Vec<Point> = (0..=50).map(|i| [i * 8_000, 3 * i * 8_000]).collect();
    assert_eq!(thinned(&run, 50, true), [run[0], run[50]]);
    assert_eq!(thinned(&run[..2], 50, true), [run[0], run[1]]);
}

#[test]
fn a_vertex_off_the_line_is_kept_unless_it_gives_land_within_the_sag() {
    let run = |y: i64| vec![[0, 0], [5_000, y], [10_000, 0]];
    // The run goes east with the road on its left (north). A vertex north of the chord is on
    // the road's side: the chord gives up to 50 mm of land.
    assert_eq!(thinned(&run(50), 50, true).len(), 2);
    assert_eq!(thinned(&run(51), 50, true).len(), 3);
    // A vertex south of the chord: the chord would enter the road. Only the lattice rounding
    // is let through (`cross^2 <= 2 |chord|^2`, 1.41 mm).
    assert_eq!(thinned(&run(-1), 50, true).len(), 2);
    assert_eq!(thinned(&run(-2), 50, true).len(), 3);
    // the other way round for an outline that gives on its right
    assert_eq!(thinned(&run(-250), 250, false).len(), 2);
    assert_eq!(thinned(&run(-251), 250, false).len(), 3);
    assert_eq!(thinned(&run(2), 250, false).len(), 3);
    // a vertex that does not project strictly inside the chord is kept: a run that turns back
    let back = vec![[0, 0], [10_000, 0], [9_800, 4], [20_000, 0]];
    assert_eq!(thinned(&back, 50, true), back);
}

#[test]
fn an_arc_is_thinned_only_where_its_chords_give_land() {
    // Counter-clockwise about the origin with the road on the left: the road is inside the
    // arc, the land outside, and a chord would cut into the road. A cap of 5 m radius in
    // samples of half a metre keeps every one: two steps would enter the road by 25 mm.
    let cap = arc(5_000.0, 0.1, 31);
    assert_eq!(thinned(&cap, 50, true).len(), cap.len());
    // On a wide arc in fine samples the lattice rounding lets a chord of two steps through:
    // it enters the road by 1.2 mm, under the 1.41 mm of the rule.
    let samples = arc(95_000.0, 0.005, 200);
    let kept = thinned(&samples, 50, true);
    assert!(
        kept.len() > 100 && kept.len() < samples.len(),
        "{}",
        kept.len()
    );
    // The same arc with the land inside it (it gives on its right): a chord sags 5 cm at
    // sqrt(8 x 95 m x 5 cm) = 6.16 m, which is 13 of these 0.475 m steps. The 200 steps become
    // 16 chords of 12 or 13 steps, the last one shorter.
    let kept = thinned(&samples, 50, false);
    assert_eq!(kept.len(), 17);
    for pair in kept.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let mid = [(a[0] + b[0]) as f64 / 2.0, (a[1] + b[1]) as f64 / 2.0];
        let sag = 95_000.0 - mid[0].hypot(mid[1]);
        assert!((0.0..=50.5).contains(&sag), "a chord sags {sag} mm");
    }
}
