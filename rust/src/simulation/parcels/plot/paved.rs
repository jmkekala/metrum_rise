// SPDX-License-Identifier: GPL-3.0-or-later

//! The user's rule for every generated plot (`PARCEL-13` round P13p, the user, 2026-12-09: "no
//! asphalt should be island in any building", and no "green caps" between the paving of a
//! yard), tested in integers on each recipe's surfaces in `R`'s frame, over every asset of the
//! pack and every form it takes:
//!
//! 1. every paved surface is part of **one connected paved area**: two rectangles are joined
//!    when they share an edge of positive length or overlap, never by a touching corner;
//! 2. the area **reaches the street**: some surface starts on `R`'s street line (`b = 0`);
//! 3. **no strip of ground narrower than [`GROUND_STRIP_MM`]** lies between two paved pieces
//!    facing each other (their extents across overlapping) unless paving covers it whole; a
//!    strip that lies on the building box is the model's (a recess between two porches) and is
//!    listed with the strips by the walls;
//! 4. **the strip kept for the border hedge** is untouched: every surface of the recipe's own
//!    paving 2,000 inside `R`'s sides and back (the pad's tie-in inset, the land the border's
//!    hedge stands beyond), a door's path (round P13m) inside `R`.
//!
//! A strip of ground narrower than [`GROUND_STRIP_MM`] between paving and the building's own box
//! is not the rule's (a planting strip by a wall is wanted in places): the test prints them for
//! review. Each recipe's tests module gives its cases (`paved_forms`); **the industry recipe's
//! arm** is one line in [`every_generated_plot_is_one_paved_area`] once its yard round has landed,
//! `super::industry::tests::paved_forms(&mut cases);`, with a `paved_forms` beside its own test
//! of one paved area, as the shops' (`shops/tests.rs`).
//!
//! The rule reads a recipe's own surfaces in `R`'s frame. Since `PARCEL-42` round YD2
//! (`docs/parcels.md` 21.36) a shop's or factory's yard lays more after them on the land
//! (`buildings/allocator/site/paving.rs`): the pad whole and the land beyond each side of the
//! pad's box whose ground is smooth enough to pave, or the whole land. Each piece abuts the
//! pad's box and reaches the land's lines but a hedged one, where it stops `GROUND_STRIP_MM`
//! short, and a fenced street row, where it stops at the fence (round YD3): the recipe's drive
//! still crosses that strip to the street, so the paved area reaches the street by the drive as
//! this rule asks; where the pad's outline is not its box, the box's
//! corners outside the outline stay ground unless the whole land is paved (open in 21.36), and
//! where the ground is not smooth the land left over keeps the open planting as before. The
//! yard is the ground's, not the recipe's, so this rule does not read it.

use super::GROUND_STRIP_MM;
use super::shops::tests::{covered, overlaps};
use crate::assets::asset::PlotNeed;

/// One form of one asset's plot: its paving in `R`'s frame, the recipe's own surfaces first and
/// the doors' paths (round P13m) from `paths` on, the building box and the need (`R`'s size).
pub(super) struct Paved {
    pub(super) name: String,
    pub(super) rects: Vec<[i64; 4]>,
    pub(super) paths: usize,
    pub(super) building: [i64; 4],
    pub(super) need: PlotNeed,
}

// Whether two rectangles are joined: an edge of positive length shared, or an overlap.
fn joined(r: [i64; 4], s: [i64; 4]) -> bool {
    let common = |k: usize| r[k + 2].min(s[k + 2]) - r[k].max(s[k]);
    let (a, b) = (common(0), common(1));
    (a >= 0 && b >= 0) && (a > 0 || b > 0)
}

/// The number of connected pieces of `paving`, by [`joined`]. Union-find, O(n²).
pub(super) fn pieces(paving: &[[i64; 4]]) -> usize {
    let mut root: Vec<usize> = (0..paving.len()).collect();
    fn find(root: &mut [usize], mut i: usize) -> usize {
        while root[i] != i {
            root[i] = root[root[i]];
            i = root[i];
        }
        i
    }
    for i in 0..paving.len() {
        for j in i + 1..paving.len() {
            if joined(paving[i], paving[j]) {
                let (a, b) = (find(&mut root, i), find(&mut root, j));
                root[a] = b;
            }
        }
    }
    (0..paving.len())
        .filter(|&i| find(&mut root, i) == i)
        .count()
}

/// The strip between `r` and `s` along axis `k` (0 along `a`, 1 along `b`) when `s` lies beyond
/// `r` by less than [`GROUND_STRIP_MM`] and their extents across overlap; `None` otherwise. O(1).
fn strip_between(r: [i64; 4], s: [i64; 4], k: usize) -> Option<[i64; 4]> {
    let o = 1 - k;
    let (c0, c1) = (r[o].max(s[o]), r[o + 2].min(s[o + 2]));
    let gap = s[k] - r[k + 2];
    if c1 <= c0 || gap <= 0 || gap >= GROUND_STRIP_MM {
        return None;
    }
    let mut strip = [0; 4];
    (strip[k], strip[k + 2], strip[o], strip[o + 2]) = (r[k + 2], s[k], c0, c1);
    Some(strip)
}

/// Every strip of ground narrower than [`GROUND_STRIP_MM`] between two paved pieces facing each
/// other that paving does not cover whole: `(strip, on the building box)`. O(n³) with the cover
/// test.
pub(super) fn narrow_ground(paving: &[[i64; 4]], building: [i64; 4]) -> Vec<([i64; 4], bool)> {
    let mut out = Vec::new();
    for &r in paving {
        for &s in paving {
            for k in 0..2 {
                let Some(strip) = strip_between(r, s, k) else {
                    continue;
                };
                if !covered(strip, paving) && !out.iter().any(|&(x, _)| x == strip) {
                    out.push((strip, overlaps(strip, building)));
                }
            }
        }
    }
    out
}

/// Every strip of ground narrower than [`GROUND_STRIP_MM`] between a paved piece and the
/// building box facing it, not paved whole: the planting strips by the walls, for review. O(n²).
fn by_the_walls(paving: &[[i64; 4]], building: [i64; 4]) -> Vec<[i64; 4]> {
    let mut out = Vec::new();
    for &r in paving {
        for k in 0..2 {
            for strip in [strip_between(r, building, k), strip_between(building, r, k)] {
                let Some(strip) = strip else { continue };
                if !covered(strip, paving) && !out.contains(&strip) {
                    out.push(strip);
                }
            }
        }
    }
    out
}

/// The rule's failures for one case, in words; empty when it holds. Strips on the building box
/// and by the walls go to `walls` (`(case, strip)`), for review.
pub(super) fn faults(case: &Paved, walls: &mut Vec<(String, [i64; 4])>) -> Vec<String> {
    let mut out = Vec::new();
    let (paving, need) = (&case.rects, &case.need);
    let n = pieces(paving);
    if n != 1 {
        out.push(format!("{} paved pieces", n));
    }
    if !paving.iter().any(|r| r[1] == 0) {
        out.push("no paving on the street line".into());
    }
    for (strip, on_box) in narrow_ground(paving, case.building) {
        if on_box {
            walls.push((case.name.clone(), strip));
        } else {
            out.push(format!("ground {strip:?} between paving"));
        }
    }
    for (i, r) in paving.iter().enumerate() {
        let inset = if i < case.paths { 2_000 } else { 0 };
        let inside =
            r[0] >= inset && r[1] >= 0 && r[2] <= need.width - inset && r[3] <= need.depth - inset;
        if !inside {
            out.push(format!("{r:?} in the hedge's strip"));
        }
    }
    for strip in by_the_walls(paving, case.building) {
        walls.push((case.name.clone(), strip));
    }
    out
}

/// The user's rule (2026-12-09, the module's): every form of every house, shop and row house of
/// the pack (and the doors pack's, with their paths) is one connected paved area that reaches
/// the street, with no ground strip under [`GROUND_STRIP_MM`] between paved pieces and the
/// hedge's strip untouched. Prints the strips of ground by the walls for review.
#[test]
fn every_generated_plot_is_one_paved_area() {
    let mut cases = Vec::new();
    super::tests::paved_forms(&mut cases);
    super::shops::tests::paved_forms(&mut cases);
    super::rows::tests::paved_forms(&mut cases);
    // the industry recipe's arm, once its yard round (P13n) has landed:
    // super::industry::tests::paved_forms(&mut cases);
    let (mut failed, mut walls) = (Vec::new(), Vec::new());
    for case in &cases {
        for fault in faults(case, &mut walls) {
            failed.push(format!("{}: {fault}", case.name));
        }
    }
    for (name, strip) in &walls {
        let across = (strip[2] - strip[0]).min(strip[3] - strip[1]);
        eprintln!("P13P by the wall: {name} {strip:?} {across} mm");
    }
    eprintln!("P13P cases {}, faults {}", cases.len(), failed.len());
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// The rule's test itself by coordinates: a corner joins nothing, a shared edge joins, a strip
/// under the width between two pieces is found, one paved whole or 2 m wide is not.
#[test]
fn the_rule_by_coordinates() {
    let a = [0, 0, 1_000, 1_000];
    assert_eq!(pieces(&[a, [1_000, 1_000, 2_000, 2_000]]), 2);
    assert_eq!(pieces(&[a, [1_000, 500, 2_000, 2_000]]), 1);
    let far = [1_600, 0, 3_000, 1_000];
    let none = [0; 4];
    assert_eq!(
        narrow_ground(&[a, far], none),
        [([1_000, 0, 1_600, 1_000], false)]
    );
    assert!(narrow_ground(&[a, far, [1_000, 0, 1_600, 1_000]], none).is_empty());
    assert!(narrow_ground(&[a, [3_000, 0, 4_000, 1_000]], none).is_empty());
}
