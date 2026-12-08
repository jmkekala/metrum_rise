// SPDX-License-Identifier: GPL-3.0-or-later

//! The border of a generated plot (`docs/parcels.md` section 21.3, step 8): the hedge's lines on
//! the plot's polygon, in integers, given the built neighbours. A frontage edge's row stands 750
//! mm inside the edge; any other edge's row stands on it, less every stretch a built parcel of
//! lower id with a generated plot lies across, so one hedge stands on a shared line whatever the
//! order of building. The cut at the paving and the walls, the laying and the hand-over at
//! removal (round P13d) are the yard's (`buildings/allocator/yard.rs`,
//! `nodes/simulation_node/vegetation_api/yard_border.rs`).

use super::super::book::ParcelBook;
use super::super::check::road_edge_flags;
use super::super::geom::{cross, dot, len2, sub};
use super::super::place::{nearest_over, nearest_over_root};
use super::super::types::{Block, Point};

/// The street row's inset from a frontage edge, millimetres (`FRONT_INSET_M`).
pub const STREET_INSET_MM: i64 = 750;

/// One straight stretch of the border, in the block's frame, millimetres. A join flag is set
/// at an end on a polygon vertex (where `plan_row`'s joint may close the corner), never at an
/// end a neighbour's stretch cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BorderStretch {
    /// Start, in the edge's direction.
    pub from: Point,
    /// End.
    pub to: Point,
    /// Whether the start lies on a polygon vertex.
    pub join_from: bool,
    /// Whether the end lies on a polygon vertex.
    pub join_to: bool,
    /// Whether the stretch is a street row, moved [`STREET_INSET_MM`] inside a frontage edge.
    pub street: bool,
}

/// A built neighbour with a generated plot, as the border reads it: its id and its polygon in
/// the same frame as the plot's.
#[derive(Clone, Copy, Debug)]
pub struct Neighbour<'a> {
    /// The book's built id. Ids only rise, so the lower id was built first.
    pub id: u64,
    /// Its polygon, counter-clockwise.
    pub polygon: &'a [Point],
}

/// Reused buffers of [`border_stretches`].
#[derive(Clone, Debug, Default)]
pub struct BorderScratch {
    taken: Vec<(i128, i128)>,
}

/// The border stretches of the plot `polygon` (counter-clockwise, `front[i]` saying edge `i` is
/// frontage) of built id `id`, given its built neighbours with generated plots, written into
/// `out` (cleared). Edges in order from the smallest vertex (lowest `x`, then `y`):
///
/// - a frontage edge: one row on the edge moved [`STREET_INSET_MM`] to its left (inward), the
///   offset rounded to the millimetre per axis (halves away from zero);
/// - any other edge: rows on the edge, less each stretch where an edge of a neighbour of lower id
///   lies on the same line (both its ends within the lattice rounding, `cross^2 <= 2 |e|^2`)
///   running the other way: the overlap of the two. Ends are rounded to the nearest millimetre.
///
/// `O(n k + s log s)` for the plot's `n` edges, the neighbours' `k` edges and `s` overlaps; no
/// allocation once `out` and `scratch` have grown.
pub fn border_stretches(
    polygon: &[Point],
    front: &[bool],
    id: u64,
    neighbours: &[Neighbour<'_>],
    scratch: &mut BorderScratch,
    out: &mut Vec<BorderStretch>,
) {
    out.clear();
    let n = polygon.len();
    let first = (0..n).min_by_key(|&i| polygon[i]).unwrap_or(0);
    for j in 0..n {
        let i = (first + j) % n;
        let (a, b) = (polygon[i], polygon[(i + 1) % n]);
        let e = sub(b, a);
        let l2 = len2(e);
        if l2 == 0 {
            continue;
        }
        if front[i] {
            // the left normal (-e.y, e.x) times the inset over |e|
            let off = [
                nearest_over_root(-2 * STREET_INSET_MM as i128 * e[1] as i128, l2) as i64,
                nearest_over_root(2 * STREET_INSET_MM as i128 * e[0] as i128, l2) as i64,
            ];
            out.push(BorderStretch {
                from: [a[0] + off[0], a[1] + off[1]],
                to: [b[0] + off[0], b[1] + off[1]],
                join_from: true,
                join_to: true,
                street: true,
            });
            continue;
        }
        let taken = &mut scratch.taken;
        taken.clear();
        let on_line = |p: Point| {
            let c = cross(e, sub(p, a));
            c * c <= 2 * l2
        };
        for nb in neighbours.iter().filter(|nb| nb.id < id) {
            let m = nb.polygon.len();
            for k in 0..m {
                let (c, d) = (nb.polygon[k], nb.polygon[(k + 1) % m]);
                if dot(sub(d, c), e) >= 0 || !on_line(c) || !on_line(d) {
                    continue;
                }
                let (tc, td) = (dot(sub(c, a), e), dot(sub(d, a), e));
                let (lo, hi) = (tc.min(td).max(0), tc.max(td).min(l2));
                if lo < hi {
                    taken.push((lo, hi));
                }
            }
        }
        taken.sort_unstable();
        // the edge's point at t / l2, rounded to the nearest millimetre
        let at = |t: i128| -> Point {
            [
                a[0] + nearest_over(t * e[0] as i128, l2) as i64,
                a[1] + nearest_over(t * e[1] as i128, l2) as i64,
            ]
        };
        let mut cur = 0;
        for &(lo, hi) in taken.iter().chain([(l2, l2)].iter()) {
            if lo > cur {
                out.push(BorderStretch {
                    from: at(cur),
                    to: at(lo),
                    join_from: cur == 0,
                    join_to: lo == l2,
                    street: false,
                });
            }
            cur = cur.max(hi);
        }
    }
}

/// The frontage of a built parcel's polygon (world millimetres) as the border reads it when it
/// is laid: `out[i]` set when edge `i` lies on a street edge or a curb return of a block under
/// the polygon (`check::road_edge_flags`, the plot's own test of frontage by geometry with the
/// curb returns), so a corner parcel's side street and its curb return are frontage too and
/// their rows stand 750 mm in (a return's chords under a metre lay nothing: `cut_row`'s least
/// piece). Read from the roads as they stand, not saved. Adopt the book first. `O(b (s + n s))` for the `b` blocks under the polygon,
/// their `s` outline edges and the polygon's `n` vertices, at a placement only.
pub fn frontage_of(book: &ParcelBook, polygon: &[Point], out: &mut Vec<bool>) {
    out.clear();
    out.resize(polygon.len(), false);
    let mut flags = Vec::new();
    let mut local = Vec::with_capacity(polygon.len());
    for key in book.blocks_of_built(polygon) {
        let Some(road_block) = book.store().block(key) else {
            continue;
        };
        let Ok(block) = Block::new(&road_block.input) else {
            continue;
        };
        let origin = road_block.origin;
        local.clear();
        local.extend(polygon.iter().map(|p| [p[0] - origin[0], p[1] - origin[1]]));
        road_edge_flags(&block, &local, &mut flags);
        for (o, f) in out.iter_mut().zip(&flags) {
            *o |= *f;
        }
    }
}
