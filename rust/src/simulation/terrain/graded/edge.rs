// SPDX-License-Identifier: GPL-3.0-or-later

//! The hidden samples beside a road edge (`TERRAIN-79`, `docs/terrain.md` "The grading
//! function"): a lattice point under a road with a visible lattice neighbour continues that
//! neighbour's ground through the road edge instead of always falling at 1:2.
//!
//! The terrain is drawn on the `GL0` lattice, and a triangle straddling a road edge has one or
//! two corners under the road. The inside rule's arm (`h - k d`) puts those corners on the
//! edge's 1:2 cone, so on level ground the triangle passed up to 8.8 cm below the edge and the
//! road's skirt showed in the gap. Here, for each visible neighbour `N` of the hidden point `P`
//! (the six neighbours of the mesh's triangles), `X` is where the lattice edge from `N` to `P`
//! first crosses a road seam, `h_X` the seam's height there, and `N`'s line through `X`, rising
//! from the road at most 1:2, bounds `P`:
//!
//! `v(P) = max(arm, min(h_P, c_P, min_N (h_X - s_N |XP|)) - 0.02 d)`
//!
//! with `h_P` and `d` the height and distance of `P`'s nearest road seam and `c_P` the lowest
//! seam height where an edge from `P` to a hidden neighbour crosses a road seam (where the
//! road's outline is concave or two roads lie side by side). The value never stands above the
//! edge's height at `P`'s nearest point or at such a crossing, falls at least 2 % into the road
//! and never lies below the arm, so a conflict keeps the arm and its wall as before. On planar
//! ground every neighbour's line is the ground's, and each lattice edge passes at most
//! `0.02 |XP|` below the road edge where it crosses it. A visible neighbour without a crossing
//! keeps the arm.
//!
//! The bake and the queries read the same inputs: a neighbour's drawn height (the base plus its
//! `f32` delta) and the road seams within [`CROSSING_REACH_M`] of `P`, the first crossing taken
//! by its fraction along the edge and, on an exact tie, by seam key, so the value is a function
//! of the point alone, whatever list the candidates come from.

use super::grade::TIE_IN_SLOPE;
use super::prune::box_distance;
use super::seams::{Seam, SeamKind};

/// The lattice step the rule reads neighbours at, at every level: `GL0`'s, metres. A coarse
/// level applies the rule only on its tiles' sides, in this form, so stitched borders between
/// levels share their samples.
pub(super) const EDGE_STEP_M: f64 = 0.5;

/// The six lattice neighbours of a point in the mesh's triangles, which split each square along
/// its `(i, j)`-`(i + 1, j + 1)` diagonal: both axes and that diagonal.
pub(super) const NEIGHBOURS: [[i64; 2]; 6] = [[1, 0], [-1, 0], [0, 1], [0, -1], [1, 1], [-1, -1]];

/// A road seam can cross the lattice edge from a point to a neighbour only within this of the
/// point, metres: the diagonal step, padded so rounding never leaves a crossing seam out.
pub(super) const CROSSING_REACH_M: f64 = EDGE_STEP_M * std::f64::consts::SQRT_2 + 1.0e-6;

// The least fall into the road, per metre of depth.
const MIN_FALL: f64 = 0.02;
// A neighbour this close to the edge gives no line through it, metres.
const MIN_RUN_M: f64 = 1.0e-6;

/// A hidden lattice point the rule applies to: under a road, nearest an ordinary road seam
/// within the inside rule's reach, and not continuing the ground across a structure mouth.
#[derive(Clone, Copy, Debug)]
pub(super) struct Hidden {
    /// World XZ.
    pub(super) at: [f64; 2],
    /// The inside rule's value, `h - k d`.
    pub(super) arm: f64,
    /// The nearest road seam's height at the point's nearest point on it.
    pub(super) height: f64,
    /// The distance to that point.
    pub(super) depth: f64,
}

/// Whether seam `seam` can cross a lattice edge from the point `at` to one of its neighbours:
/// a road seam whose box lies within [`CROSSING_REACH_M`]. `O(1)`.
pub(super) fn may_cross(seam: &Seam, at: [f64; 2]) -> bool {
    seam.kind == SeamKind::Road
        && box_distance(seam.box_xz(), [at[0], at[1], at[0], at[1]]) <= CROSSING_REACH_M
}

/// The hidden point's value from its neighbours' drawn heights (`neighbour(k)` for
/// [`NEIGHBOURS`]`[k]`, `None` where the neighbour is hidden too) and the candidate seams
/// `candidates` (indices into `seams` that [`may_cross`] at the point; any superset of those
/// gives the same bits). Besides the visible neighbours' lines, the value stays at most the
/// lowest seam height where an edge to a hidden neighbour crosses a road seam, so such an edge
/// that leaves the road and comes back (a concave corner, two roads side by side) passes under
/// the edge there too. The arm where some visible neighbour's edge crosses no
/// seam or no neighbour gives a line. `O(6 x candidates)`, no allocation.
pub(super) fn hidden_value(
    hidden: &Hidden,
    seams: &[Seam],
    candidates: &[u32],
    mut neighbour: impl FnMut(usize) -> Option<f64>,
) -> f64 {
    let k = TIE_IN_SLOPE;
    let p = hidden.at;
    let (mut bound, mut lined) = (hidden.height, false);
    for (index, [di, dj]) in NEIGHBOURS.into_iter().enumerate() {
        let ground = neighbour(index);
        let n = [
            p[0] + EDGE_STEP_M * di as f64,
            p[1] + EDGE_STEP_M * dj as f64,
        ];
        let crossings = crossings(seams, candidates, n, p);
        let Some(ground) = ground else {
            if let Some(Crossings { lowest, .. }) = crossings {
                bound = bound.min(lowest);
            }
            continue;
        };
        let Some(Crossings {
            along,
            height: edge,
            ..
        }) = crossings
        else {
            return hidden.arm;
        };
        let length = EDGE_STEP_M * ((di * di + dj * dj) as f64).sqrt();
        let run = along * length;
        if run < MIN_RUN_M {
            continue;
        }
        // `N`'s line through `X`, continued to `P`, rising from the road at most 1:2. A line
        // falling into the road steeper than the arm leaves the arm standing; clamped, it would
        // pass above the edge where the ground beyond rises steeper than 1:2 along the edge
        // (a steep street's side, Kuopio).
        let slope = ((ground - edge) / run).max(-k);
        bound = bound.min(edge - slope * (length - run));
        lined = true;
    }
    if !lined {
        return hidden.arm;
    }
    hidden.arm.max(bound - MIN_FALL * hidden.depth)
}

// Where a lattice edge crosses road seams: its first crossing from the neighbour (the fraction
// along the edge and the seam's height there) and the lowest seam height over all its crossings.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Crossings {
    along: f64,
    height: f64,
    lowest: f64,
}

// The crossings of the lattice edge from `n` to `p` with the candidate seams, `None` without
// one: the first by the least fraction and, on an exact tie, the least seam key, so the answer
// does not depend on the candidates' order or on candidates that cross nowhere.
fn crossings(seams: &[Seam], candidates: &[u32], n: [f64; 2], p: [f64; 2]) -> Option<Crossings> {
    let mut best: Option<(Crossings, &Seam)> = None;
    for &index in candidates {
        let seam = &seams[index as usize];
        let Some((along, height)) = crossing(seam, n, p) else {
            continue;
        };
        best = Some(match best {
            None => (
                Crossings {
                    along,
                    height,
                    lowest: height,
                },
                seam,
            ),
            Some((first, first_seam)) => {
                let lowest = first.lowest.min(height);
                if along < first.along || (along == first.along && seam.key() < first_seam.key()) {
                    (
                        Crossings {
                            along,
                            height,
                            lowest,
                        },
                        seam,
                    )
                } else {
                    (Crossings { lowest, ..first }, first_seam)
                }
            }
        });
    }
    best.map(|(crossings, _)| crossings)
}

// Where the lattice edge from `n` to `p` crosses `seam` (both closed): the fraction along the
// edge and the seam's height there. Parallel lines never cross. Most candidate seams cross
// none of a point's six edges, so a quotient the numerator's sign or size puts outside `[0, 1]`
// is rejected before its division ([`outside_unit`]), with the same answers.
fn crossing(seam: &Seam, n: [f64; 2], p: [f64; 2]) -> Option<(f64, f64)> {
    let d = [p[0] - n[0], p[1] - n[1]];
    let e = [seam.b[0] - seam.a[0], seam.b[2] - seam.a[2]];
    let denominator = d[0] * e[1] - d[1] * e[0];
    if denominator == 0.0 {
        return None;
    }
    let f = [seam.a[0] - n[0], seam.a[2] - n[1]];
    let along = f[0] * e[1] - f[1] * e[0];
    if outside_unit(along, denominator) {
        return None;
    }
    let t = f[0] * d[1] - f[1] * d[0];
    if outside_unit(t, denominator) {
        return None;
    }
    let (along, t) = (along / denominator, t / denominator);
    ((0.0..=1.0).contains(&along) && (0.0..=1.0).contains(&t))
        .then(|| (along, seam.a[1] + (seam.b[1] - seam.a[1]) * t))
}

// Whether the rounded quotient `numerator / denominator` (`denominator` nonzero) surely lies
// outside the closed `[0, 1]`, so the division can be skipped. Opposite signs give a negative
// quotient, which `[0, 1]` holds only if it rounds to `-0.0`: below `2^-1075` in magnitude, which
// a numerator above `1e-300` cannot reach unless `|denominator|` exceeds `4e23` (it is a lattice
// edge, under a metre, times a seam's length). A numerator above `|denominator| (1 + 1e-9)` gives
// a quotient above 1 by far more than the product's and the division's rounding. Otherwise
// `false`, and the caller divides. `O(1)`.
fn outside_unit(numerator: f64, denominator: f64) -> bool {
    (numerator.abs() > 1.0e-300 && (numerator < 0.0) != (denominator < 0.0))
        || numerator.abs() > denominator.abs() * (1.0 + 1.0e-9)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seam(a: [f64; 3], b: [f64; 3]) -> Seam {
        Seam {
            a,
            b,
            kind: SeamKind::Road,
            retained: false,
        }
    }

    #[test]
    fn level_ground_meets_the_edge_and_a_cut_keeps_its_line() {
        // A road edge along x = 0.2, the road at x > 0.2, its top at 1.0; `P` at (0.5, 0) lies
        // 0.3 m inside, so its arm is 0.85.
        let seams = [seam([0.2, 1.0, -10.0], [0.2, 1.0, 10.0])];
        let hidden = Hidden {
            at: [0.5, 0.0],
            arm: 1.0 - TIE_IN_SLOPE * 0.3,
            height: 1.0,
            depth: 0.3,
        };
        // Level ground at the edge's height: the line is level, less the 2 % fall.
        let level = |k: usize| (NEIGHBOURS[k][0] < 0).then_some(1.0);
        let value = hidden_value(&hidden, &seams, &[0], level);
        assert!((value - (1.0 - 0.02 * 0.3)).abs() < 1e-12, "{value}");
        // Ground rising away at 1:4: the line through the edge falls at 1:4 under the road.
        let rising = |k: usize| (NEIGHBOURS[k][0] < 0).then_some(1.0 + 0.25 * 0.2);
        let value = hidden_value(&hidden, &seams, &[0], rising);
        assert!(
            (value - (1.0 - 0.25 * 0.3 - 0.02 * 0.3)).abs() < 1e-12,
            "{value}"
        );
        // Ground falling away at 1:4: never above the edge.
        let falling = |k: usize| (NEIGHBOURS[k][0] < 0).then_some(1.0 - 0.25 * 0.2);
        let value = hidden_value(&hidden, &seams, &[0], falling);
        assert!((value - (1.0 - 0.02 * 0.3)).abs() < 1e-12, "{value}");
        // Steeper than 1:2 the arm stands; a visible neighbour without a crossing keeps it.
        let steep = |k: usize| (NEIGHBOURS[k][0] < 0).then_some(2.0);
        assert_eq!(hidden_value(&hidden, &seams, &[0], steep), hidden.arm);
        assert_eq!(hidden_value(&hidden, &seams, &[], level), hidden.arm);
        assert_eq!(hidden_value(&hidden, &seams, &[0], |_| None), hidden.arm);
    }

    #[test]
    fn the_first_crossing_is_order_free() {
        // Two seams crossing the edge from (0, 0) to (0.5, 0) at 0.1 and 0.3, and one sharing
        // the first's crossing point (a chain vertex) at another height.
        let seams = [
            seam([0.3, 5.0, -1.0], [0.3, 5.0, 1.0]),
            seam([0.1, 2.0, -1.0], [0.1, 2.0, 0.0]),
            seam([0.1, 2.0, 0.0], [0.1, 3.0, 1.0]),
        ];
        let orders: [&[u32]; 3] = [&[0, 1, 2], &[2, 1, 0], &[1, 0, 2]];
        let answers = orders.map(|order| crossings(&seams, order, [0.0, 0.0], [0.5, 0.0]));
        assert_eq!(answers[0], answers[1]);
        assert_eq!(answers[0], answers[2]);
        assert_eq!(answers[0].map(|c| (c.along, c.lowest)), Some((0.2, 2.0)));
    }
}
