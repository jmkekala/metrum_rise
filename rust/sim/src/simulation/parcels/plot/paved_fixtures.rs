// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `paved` that other test modules use too.

#[cfg(test)]
use crate::assets::asset::PlotNeed;
#[cfg(test)]
use crate::simulation::parcels::plot::GROUND_STRIP_MM;
#[cfg(test)]
use crate::simulation::parcels::plot::shops::fixtures::{covered, overlaps};

#[cfg(test)]
/// One form of one asset's plot: its paving in `R`'s frame, the recipe's own surfaces first and
/// the doors' paths (round P13m) from `paths` on, the building box and the need (`R`'s size).
pub(super) struct Paved {
    pub(super) name: String,
    pub(super) rects: Vec<[i64; 4]>,
    pub(super) paths: usize,
    pub(super) building: [i64; 4],
    pub(super) need: PlotNeed,
}

#[cfg(test)]
// Whether two rectangles are joined: an edge of positive length shared, or an overlap.
fn joined(r: [i64; 4], s: [i64; 4]) -> bool {
    let common = |k: usize| r[k + 2].min(s[k + 2]) - r[k].max(s[k]);
    let (a, b) = (common(0), common(1));
    (a >= 0 && b >= 0) && (a > 0 || b > 0)
}

#[cfg(test)]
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

#[cfg(test)]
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

#[cfg(test)]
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

#[cfg(test)]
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

#[cfg(test)]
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
