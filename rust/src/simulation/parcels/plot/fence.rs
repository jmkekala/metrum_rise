// SPDX-License-Identifier: GPL-3.0-or-later

//! The steel fence on an industrial plot's border (`PARCEL-13` round P13v, `docs/parcels.md`
//! section 21.3, step 8): the plan in integers, millimetres, from the border's pieces as the cut
//! at the paving leaves them, the site's gate Driveways and the fence family's numbers. No
//! search: each rule below is one pass.
//!
//! - **Gates.** A Driveway whose width is a gate piece's opening (the truck lane's 4,500, the
//!   court aisle's 6,000) and whose axis crosses a stretch square (within 1 %) inside an
//!   opening of the cut no wider than its width and 1,700 (the cut's 600 clearance and one
//!   250 sample each side) moves that opening's two posts to the paving's edges, each one post
//!   radius outside: the opening is the Driveway's width. Its leaf parks on the side away from
//!   the nearer end of the stretch (backward on a tie): a right gate parking backward, a left
//!   one parking forward, the yard (-Z) side inward either way; only where the fence on that
//!   side runs straight, as one piece, for the leaf's reach (`park` less a radius from its
//!   post). Else the opening stays open with its two posts.
//! - **Short pieces.** A piece no one scale closes (under `u lo`, or between `u hi` and
//!   `2 u lo`, `u` the half bay's pitch: under 1,000 and 1,500 to 2,000 with the shipped
//!   family) loses the post it shares with a neighbour running on in one line, the previous
//!   first, and the two become one piece, until it closes or no such neighbour is left; then
//!   it stands open between its two posts.
//! - **Bays.** A piece of length `L` (the nearest millimetre) takes `k` half pitches at one
//!   scale `s = L / (k u)`: of `k = floor(L / u)` and `k + 1` the one whose `s` lies nearest 1
//!   (the fewer pieces on a tie), within the family's range; `k / 2` whole bays, then the half
//!   bay when `k` is odd, a post on every joint, each joint the piece's point at its share of
//!   `k` rounded to the millimetre.
//! - **Posts.** Every piece end and joint, once: pieces meeting at a corner share their post.
//!
//! `O(p + d p)` for the `p` pieces and the `d` Driveways, and `O(p^2)` at worst for the merges
//! (each merge removes a piece); no allocation once `out` has grown, but the pieces' copy.

use super::super::geom::{dot, len2, sub};
use super::super::place::nearest_over;
use super::super::types::Point;
use super::border::{ahead, meet};

/// One piece of the border between two posts as the cut leaves it, on stretch `line`, running
/// with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FencePiece {
    /// Start, millimetres.
    pub from: Point,
    /// End.
    pub to: Point,
    /// The index of the stretch it lies on.
    pub line: usize,
}

/// A Driveway of the site as the fence reads it: its point, its forward direction (any length)
/// and its width, millimetres.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FenceDriveway {
    /// The Driveway's point.
    pub at: Point,
    /// Its forward direction.
    pub forward: Point,
    /// Its width.
    pub width: i64,
}

/// The family's numbers the plan reads (`LineFamily`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FenceNumbers {
    /// The full bay's pitch, millimetres.
    pub pitch: i64,
    /// The bays' least and greatest scale, thousandths.
    pub scale: [i64; 2],
    /// The post's radius, millimetres.
    pub radius: i64,
    /// The gates' (opening, park reach) in millimetres, by opening.
    pub gates: Vec<(i64, i64)>,
}

/// A bay from joint to joint; `half` for the half bay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FenceBay {
    /// Its first joint.
    pub from: Point,
    /// Its second joint.
    pub to: Point,
    /// Whether it is the half bay.
    pub half: bool,
}

/// A gate's parked leaf: at the opening's edge plane `edge` on its parking side, parking toward
/// `toward` (a point `park` along the fence from `edge`), of opening `opening`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FenceGate {
    /// The edge plane's point on the fence line: the gate piece's pivot.
    pub edge: Point,
    /// The far end of the parked leaf.
    pub toward: Point,
    /// The opening, millimetres: which gate piece.
    pub opening: i64,
    /// Whether the right hand (the leaf parks against the stretch's direction).
    pub right: bool,
}

/// The fence of one plot.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FencePlan {
    /// The posts, sorted, once each.
    pub posts: Vec<Point>,
    /// The bays, along the pieces in order.
    pub bays: Vec<FenceBay>,
    /// The pieces standing open between their two posts (no scale closes them).
    pub open: Vec<(Point, Point)>,
    /// The parked leaves.
    pub gates: Vec<FenceGate>,
    /// The gate openings, each from its one post to its other.
    pub openings: Vec<(Point, Point)>,
}

// The length of `e`, rounded to the nearest millimetre. O(1).
fn length(e: Point) -> i64 {
    let l2 = len2(e);
    let mut r = (l2 as f64).sqrt() as i128;
    while r * r > l2 {
        r -= 1;
    }
    while (r + 1) * (r + 1) <= l2 {
        r += 1;
    }
    // nearest: r or r + 1, by (r + 1/2)^2 = r^2 + r + 1/4
    (if l2 - r * r > r { r + 1 } else { r }) as i64
}

// The point of the segment `a`-`b` at `num / den` of its way, rounded to the millimetre.
fn at(a: Point, b: Point, num: i64, den: i64) -> Point {
    let e = sub(b, a);
    [
        a[0] + nearest_over(e[0] as i128 * num as i128, den as i128) as i64,
        a[1] + nearest_over(e[1] as i128 * num as i128, den as i128) as i64,
    ]
}

// `a` moved `d` millimetres along `e`, rounded to the millimetre.
fn along(a: Point, e: Point, d: i64) -> Point {
    at(a, [a[0] + e[0], a[1] + e[1]], d, length(e))
}

impl FenceNumbers {
    // The half bay's pitch.
    fn unit(&self) -> i64 {
        self.pitch / 2
    }

    /// The count of half pitches that closes a piece `l` millimetres long at one scale within
    /// the range, the scale nearest 1 (the fewer pieces on a tie); `None` when none does.
    /// O(1).
    pub fn half_pitches(&self, l: i64) -> Option<i64> {
        let u = self.unit();
        let k0 = l / u;
        // |l / (k u) - 1| compared across the two: |l - k u| / k, by cross multiplication
        let fits = |k: i64| {
            k >= 1 && self.scale[0] * k * u <= 1000 * l && 1000 * l <= self.scale[1] * k * u
        };
        let (a, b) = (k0, k0 + 1);
        let better = if a < 1 {
            b
        } else {
            // |l - a u| * b <= |l - b u| * a: `a`, the fewer, wins a tie
            if (l - a * u).abs() * b <= (b * u - l).abs() * a {
                a
            } else {
                b
            }
        };
        fits(better).then_some(better)
    }
}

// Whether `q` runs on from `p` in one line: `p`'s end is `q`'s start and the three points lie
// on one line within the lattice rounding (`cross^2 <= 2 |e|^2`), going on forwards.
fn in_line(p: (Point, Point), q: (Point, Point)) -> bool {
    if p.1 != q.0 {
        return false;
    }
    let e = sub(q.1, p.0);
    let c = super::super::geom::cross(e, sub(p.1, p.0));
    c * c <= 2 * len2(e) && dot(sub(p.1, p.0), sub(q.1, q.0)) > 0
}

/// The fence plan of `pieces` (the cut's pieces, in the border's order, on the stretches whose
/// ends are `lines`), with the site's `driveways`, by the module's rules, written into `out`
/// (cleared).
pub fn plan_fence(
    pieces: &[FencePiece],
    lines: &[(Point, Point)],
    driveways: &[FenceDriveway],
    numbers: &FenceNumbers,
    out: &mut FencePlan,
) {
    *out = FencePlan::default();
    let mut runs: Vec<(Point, Point)> = pieces.iter().map(|p| (p.from, p.to)).collect();
    let r = numbers.radius;
    // Gates: one pass over the Driveways, each against the openings between two pieces of one
    // stretch
    for d in driveways {
        let Some(&(opening, park)) = numbers.gates.iter().find(|g| g.0 == d.width) else {
            continue;
        };
        for k in 0..pieces.len().saturating_sub(1) {
            let (p, q) = (pieces[k], pieces[k + 1]);
            if p.line != q.line {
                continue;
            }
            let (a, b) = lines[p.line];
            let e = sub(b, a);
            // square: the axis's dot with the line within 1 % of their lengths' product
            let dp = dot(e, d.forward);
            if 10_000 * dp * dp > len2(e) * len2(d.forward) {
                continue;
            }
            let Some(c) = meet(a, e, d.at, d.forward) else {
                continue;
            };
            let gap = length(sub(q.from, p.to));
            if !(ahead(p.to, c, e) && ahead(c, q.from, e)) || gap > opening + 1_700 {
                continue;
            }
            let half = opening / 2;
            let (back_edge, front_edge) = (along(c, [-e[0], -e[1]], half), along(c, e, half));
            runs[k].1 = along(back_edge, [-e[0], -e[1]], r);
            runs[k + 1].0 = along(front_edge, e, r);
            out.openings.push((runs[k].1, runs[k + 1].0));
            // the side away from the nearer end of the stretch; backward on a tie
            let backward = len2(sub(c, b)) <= len2(sub(c, a));
            let (edge, dir, side) = if backward {
                (back_edge, [-e[0], -e[1]], runs[k])
            } else {
                (front_edge, e, runs[k + 1])
            };
            if length(sub(side.1, side.0)) >= park - r {
                out.gates.push(FenceGate {
                    edge,
                    toward: along(edge, dir, park),
                    opening,
                    right: backward,
                });
            }
        }
    }
    // Short pieces join a neighbour in line, the previous first
    let closes = |run: &(Point, Point)| numbers.half_pitches(length(sub(run.1, run.0))).is_some();
    let mut changed = true;
    while changed {
        changed = false;
        let n = runs.len();
        for i in 0..n {
            if closes(&runs[i]) || n < 2 {
                continue;
            }
            let (prev, next) = ((i + n - 1) % n, (i + 1) % n);
            if in_line(runs[prev], runs[i]) {
                runs[prev].1 = runs[i].1;
            } else if in_line(runs[i], runs[next]) {
                runs[next].0 = runs[i].0;
            } else {
                continue;
            }
            runs.remove(i);
            changed = true;
            break;
        }
    }
    // Bays and posts
    for &(a, b) in &runs {
        out.posts.push(a);
        out.posts.push(b);
        let Some(k) = numbers.half_pitches(length(sub(b, a))) else {
            out.open.push((a, b));
            continue;
        };
        let mut last = a;
        let mut u = 0;
        while u < k {
            let step = if k - u >= 2 { 2 } else { 1 };
            u += step;
            let joint = if u == k { b } else { at(a, b, u, k) };
            out.bays.push(FenceBay {
                from: last,
                to: joint,
                half: step == 1,
            });
            if u < k {
                out.posts.push(joint);
            }
            last = joint;
        }
    }
    out.posts.sort_unstable();
    out.posts.dedup();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbers() -> FenceNumbers {
        FenceNumbers {
            pitch: 2_500,
            scale: [800, 1_200],
            radius: 33,
            gates: vec![(4_500, 6_320), (6_000, 8_420)],
        }
    }

    #[test]
    fn every_length_of_two_metres_or_more_and_one_to_one_and_a_half_closes() {
        let n = numbers();
        for l in 1..60_000 {
            let k = n.half_pitches(l);
            let closes = (1_000..=1_500).contains(&l) || l >= 2_000;
            assert_eq!(k.is_some(), closes, "{l}");
            if let Some(k) = k {
                // the scale within range, nearest 1 of the two counts
                assert!(
                    800 * k * 1_250 <= 1000 * l && 1000 * l <= 1_200 * k * 1_250,
                    "{l}"
                );
            }
        }
        // 3,000 lies as far from two half pitches (s 1.2) as from three (s 0.8): the fewer
        // pieces, one bay; a millimetre more takes a bay and a half
        assert_eq!(n.half_pitches(2_500), Some(2));
        assert_eq!(n.half_pitches(3_000), Some(2));
        assert_eq!(n.half_pitches(3_001), Some(3));
    }

    #[test]
    fn a_square_plot_is_closed_by_bays_with_one_post_at_every_joint() {
        let (w, d) = (60_000, 50_000);
        let corners: [Point; 4] = [[0, 0], [w, 0], [w, d], [0, d]];
        let lines: Vec<(Point, Point)> =
            (0..4).map(|i| (corners[i], corners[(i + 1) % 4])).collect();
        let pieces: Vec<FencePiece> = (0..4)
            .map(|i| FencePiece {
                from: lines[i].0,
                to: lines[i].1,
                line: i,
            })
            .collect();
        let mut plan = FencePlan::default();
        plan_fence(&pieces, &lines, &[], &numbers(), &mut plan);
        // 60 m: 48 half pitches, 24 bays; 50 m: 40, 20 bays
        assert_eq!(plan.bays.len(), 2 * 24 + 2 * 20);
        assert!(plan.bays.iter().all(|b| !b.half));
        assert_eq!(plan.posts.len(), 88);
        assert!(plan.open.is_empty());
    }

    #[test]
    fn a_short_piece_joins_its_neighbour_in_line_and_stands_open_alone() {
        let lines = [([0, 0], [10_000, 0])];
        let piece = |from: Point, to: Point| FencePiece { from, to, line: 0 };
        // 6.2 m then 1.7 m in one line: one piece of 7.9 m
        let mut plan = FencePlan::default();
        plan_fence(
            &[piece([0, 0], [6_200, 0]), piece([6_200, 0], [7_900, 0])],
            &lines,
            &[],
            &numbers(),
            &mut plan,
        );
        assert!(plan.open.is_empty());
        assert!(!plan.posts.contains(&[6_200, 0]));
        assert_eq!(plan.bays.last().unwrap().to, [7_900, 0]);
        // alone, 1.7 m stands open between its posts
        plan_fence(
            &[piece([0, 0], [1_700, 0])],
            &lines,
            &[],
            &numbers(),
            &mut plan,
        );
        assert_eq!(plan.open, vec![([0, 0], [1_700, 0])]);
        assert_eq!(plan.posts, vec![[0, 0], [1_700, 0]]);
    }

    #[test]
    fn a_truck_lane_takes_a_parked_leaf_away_from_the_nearer_corner() {
        // the street row along x, the lane's axis at x = 20,000 crossing it square, the cut's
        // opening 0.75 m beyond the lane's paving each side
        let lines = [([0, 750], [60_000, 750])];
        let pieces = [
            FencePiece {
                from: [0, 750],
                to: [17_000, 750],
                line: 0,
            },
            FencePiece {
                from: [23_000, 750],
                to: [60_000, 750],
                line: 0,
            },
        ];
        let lane = FenceDriveway {
            at: [20_000, 0],
            forward: [0, 1_000],
            width: 4_500,
        };
        let mut plan = FencePlan::default();
        plan_fence(&pieces, &lines, &[lane], &numbers(), &mut plan);
        assert_eq!(plan.openings, vec![([17_717, 750], [22_283, 750])]);
        // nearer the start: the leaf parks forward, a left gate, from the front edge
        assert_eq!(
            plan.gates,
            vec![FenceGate {
                edge: [22_250, 750],
                toward: [28_570, 750],
                opening: 4_500,
                right: false
            }]
        );
        // a wider mouth (an opening of 6.3 m) takes no gate
        let wide = [
            pieces[0],
            FencePiece {
                from: [24_000, 750],
                ..pieces[1]
            },
        ];
        plan_fence(&wide, &lines, &[lane], &numbers(), &mut plan);
        assert!(plan.gates.is_empty() && plan.openings.is_empty());
    }
}
