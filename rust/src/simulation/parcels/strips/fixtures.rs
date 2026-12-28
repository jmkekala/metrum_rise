// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `strips::tests` that other test modules use too.

use crate::simulation::parcels::strips::mesh::{Mesh, NONE};
use crate::simulation::parcels::strips::skeleton::skeleton;
use crate::simulation::parcels::types::{Block, EdgeKind, Parcel, Profile};
use rayon::prelude::*;

/// The walls of the strips' first growth on `block` under `profile`, for the review of
/// 2026-12-09 (`docs/parcels.md` 20.24, round Q1): each wall once, its two ends in the block's
/// millimetres and the outline edges whose faces lie on either side of it (`NONE` for none).
/// Every street edge moves, and every run of curb returns beside one, as `rows::cut_rows`
/// grows the skeleton before any shallow stretch gives up. A probe's reader only.
pub(in crate::simulation::parcels) fn skeleton_walls(
    block: &Block,
    profile: &Profile,
) -> Vec<([f64; 2], [f64; 2], usize, usize)> {
    use super::mesh::{K_ARC, to_f64};
    let pts = block.outline();
    let n = pts.len();
    let kinds = block.edge_kinds();
    let moves: Vec<bool> = (0..n)
        .map(|j| match kinds[j] {
            EdgeKind::Street => true,
            EdgeKind::CurbReturn => {
                // a run of curb returns moves when a street edge stands at either end of it
                let mut a = j;
                while kinds[a] == EdgeKind::CurbReturn && (a + n - 1) % n != j {
                    a = (a + n - 1) % n;
                }
                let mut b = j;
                while kinds[b] == EdgeKind::CurbReturn && (b + 1) % n != j {
                    b = (b + 1) % n;
                }
                kinds[a] == EdgeKind::Street || kinds[b] == EdgeKind::Street
            }
            EdgeKind::Land => false,
        })
        .collect();
    let mut m = Mesh::with_room(3 * n + 32, 8 * n + 64);
    if skeleton(&mut m, pts, &moves, &[], to_f64(profile.depth)).is_err() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for h in 0..m.from.len() {
        if m.kind[h] != K_ARC || m.dead[h] {
            continue;
        }
        let t = m.twin[h];
        if t != NONE && t < h {
            continue;
        }
        let other = if t == NONE { NONE } else { m.face[t] };
        out.push((
            m.pos[m.find(m.from[h])],
            m.pos[m.find(m.to[h])],
            m.face[h],
            other,
        ));
    }
    out
}

/// The two parcels at each live mark of `block` (`PARCEL-80`, rule 4), as indices into
/// `parcels`: the one before the corner point, then the one after. Asserts the rule on each:
/// the corner point is a vertex of exactly two parcels, the first holds the rounding from its
/// first vertex to the corner point, the second from the corner point to its last vertex, and
/// no parcel holds both ends of the rounding (none runs round the corner).
pub(in crate::simulation::parcels) fn fan_pieces(
    block: &Block,
    parcels: &[Parcel],
    profile: &Profile,
) -> Vec<[usize; 2]> {
    use crate::simulation::parcels::corner_cut::live_marks;
    let pts = block.outline();
    let n = pts.len();
    let given: Vec<(u32, u32)> = block.corners().iter().map(|&[f, l]| (f, l)).collect();
    let holds = |i: usize, v: usize| parcels[i].polygon.contains(&pts[v]);
    let run = |from: usize, to: usize| {
        let mut out = vec![from];
        let mut v = from;
        while v != to {
            v = (v + 1) % n;
            out.push(v);
        }
        out
    };
    let mut out = Vec::new();
    for m in live_marks(block, &given, profile.rect_width) {
        let (f, a, l) = (m.first as usize, m.at as usize, m.last as usize);
        let at: Vec<usize> = (0..parcels.len()).filter(|&i| holds(i, a)).collect();
        assert_eq!(at.len(), 2, "two parcels meet at the corner point {:?}", pts[a]);
        let before = run(f, a);
        let (b, c) = if before.iter().all(|&v| holds(at[0], v)) {
            (at[0], at[1])
        } else {
            (at[1], at[0])
        };
        assert!(before.iter().all(|&v| holds(b, v)), "the rounding up to the corner point");
        assert!(run(a, l).iter().all(|&v| holds(c, v)), "the rounding from the corner point");
        assert!(
            !(0..parcels.len()).any(|i| holds(i, f) && holds(i, l)),
            "no parcel runs round the corner at {:?}",
            pts[a]
        );
        out.push([b, c]);
    }
    out
}
