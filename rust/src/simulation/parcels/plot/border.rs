// SPDX-License-Identifier: GPL-3.0-or-later

//! The border of a generated plot (`docs/parcels.md` section 21.3, step 8): the hedge's lines on
//! the plot's polygon, in integers, given the built neighbours. A frontage edge's row stands 750
//! mm inside the edge; any other edge's row stands on it, less every stretch a built parcel of
//! lower id with a generated plot lies across, so one hedge stands on a shared line whatever the
//! order of building. A seam piece in line with the edge before it is part of that edge's row,
//! and at a street corner the rows meet or a chamfer joins them across the curb return (round
//! P13o, [`border_lines`]). The cut at the paving and the walls, the laying and the hand-over at
//! removal (round P13d) are the yard's (`buildings/allocator/yard.rs`,
//! `nodes/simulation_node/vegetation_api/yard_border.rs`).

use super::super::book::ParcelBook;
use super::super::check::road_edge_flags;
use super::super::geom::{Place, cross, dot, len2, point_in_polygon, sub};
use super::super::place::{nearest_over, nearest_over_root};
use super::super::types::{Block, Point};

/// The street row's inset from a frontage edge, millimetres (`FRONT_INSET_M`).
pub const STREET_INSET_MM: i64 = 750;

/// Half the low hedge's body width, millimetres (its module is 0.6 m wide,
/// `vegetation_api::placement`'s `HEDGE_WIDTH_M`): a street row's outer face stands
/// `STREET_INSET_MM - HEDGE_HALF_WIDTH_MM` inside its edge, which is what the corner rule keeps
/// on the plot.
pub const HEDGE_HALF_WIDTH_MM: i64 = 300;

// How far a fenced neighbour's edge may stand off a line and still hold it, millimetres: the
// land uses' 5 mm seam (section 20.3) with room for the lattice's rounding.
const SEAM_MM: i128 = 10;

// The least row the border lays, millimetres: a piece of a row shorter than this is dropped
// (`cut_row`'s least piece), so a frontage chord under it (a curb return's) lays nothing.
const LEAST_ROW_MM: i64 = 1_000;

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

/// One row line of the border before a neighbour takes a stretch of it ([`border_lines`]): a
/// run of the polygon's edges in one line (on the line for a side or rear run, moved
/// [`STREET_INSET_MM`] in for a frontage run), its ends moved to the corner rule's meeting
/// points; or the chamfer across a wide curb return.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BorderLine {
    /// Start, in the polygon's direction.
    pub from: Point,
    /// End.
    pub to: Point,
    /// Whether it is a street row.
    pub street: bool,
    /// The polygon edges it stands for: the first edge's index and how many follow it (for a
    /// chamfer, the curb return's chords). The identity a player's cut is kept by.
    pub edges: (usize, usize),
}

impl BorderLine {
    /// Whether polygon edge `i` of a polygon of `n` edges is one this line stands for.
    pub fn holds(&self, i: usize, n: usize) -> bool {
        (i + n - self.edges.0) % n < self.edges.1
    }
}

/// A built neighbour with a generated plot, as the border reads it: its id and its polygon in
/// the same frame as the plot's.
#[derive(Clone, Copy, Debug)]
pub struct Neighbour<'a> {
    /// The book's built id. Ids only rise, so the lower id was built first.
    pub id: u64,
    /// Its polygon, counter-clockwise.
    pub polygon: &'a [Point],
    /// Whether its border is the fence (round P13v): it lays every line it shares, whatever
    /// the ids, but a line shared with a fenced neighbour of lower id.
    pub fenced: bool,
}

/// Reused buffers of [`border_stretches`] and [`border_lines`].
#[derive(Clone, Debug, Default)]
pub struct BorderScratch {
    taken: Vec<(i128, i128)>,
    edges: Vec<usize>,
    runs: Vec<Run>,
    lines: Vec<BorderLine>,
}

// A run of polygon edges in one line: its polygon vertices `a` and `b`, its row's ends, its
// first edge and the count of edges, and whether the corner rule left it a row.
#[derive(Clone, Copy, Debug)]
struct Run {
    a: Point,
    b: Point,
    from: Point,
    to: Point,
    street: bool,
    edges: (usize, usize),
    kept: bool,
}

impl Run {
    fn long(&self) -> bool {
        len2(sub(self.b, self.a)) >= (LEAST_ROW_MM * LEAST_ROW_MM) as i128
    }
}

// `p + q`.
fn add(p: Point, q: Point) -> Point {
    [p[0] + q[0], p[1] + q[1]]
}

// The direction `e`'s left normal times `d` over `|e|`, rounded to the millimetre per axis,
// halves away from zero (18.1's second term).
fn inset(e: Point, d: i64) -> Point {
    let l2 = len2(e);
    [
        nearest_over_root(-2 * d as i128 * e[1] as i128, l2) as i64,
        nearest_over_root(2 * d as i128 * e[0] as i128, l2) as i64,
    ]
}

/// Where the line through `p` along `dp` meets the line through `q` along `dq`, rounded to the
/// nearest millimetre; `None` for parallel lines. O(1).
pub(crate) fn meet(p: Point, dp: Point, q: Point, dq: Point) -> Option<Point> {
    let (mut num, mut den) = (cross(sub(q, p), dq), cross(dp, dq));
    if den == 0 {
        return None;
    }
    if den < 0 {
        (num, den) = (-num, -den);
    }
    Some([
        p[0] + nearest_over(dp[0] as i128 * num, den) as i64,
        p[1] + nearest_over(dp[1] as i128 * num, den) as i64,
    ])
}

/// Whether `q` lies strictly ahead of `p` along `d`. O(1).
pub(crate) fn ahead(p: Point, q: Point, d: Point) -> bool {
    dot(sub(q, p), d) > 0
}

/// The row lines of the border of the plot `polygon` (counter-clockwise, `front[i]` saying edge
/// `i` is frontage), written into `out` (cleared), in order from the run holding the smallest
/// vertex (lowest `x`, then `y`):
///
/// - **A piece in line** (round P13o): an edge under a metre (which lays no row of its own) that
///   goes on in one line with the edge before it, its vertex within the lattice rounding of the
///   line through its two neighbours (`cross^2 <= 2 |e|^2`, section 6) and going on forwards,
///   with the same frontage, is part of that edge's row (with the edge after it when none goes
///   before it in line): a joined plot's 5 mm seam pieces. Two edges of a metre or more in line
///   stay two rows, split at their vertex, where a neighbour's shared stretch may begin.
/// - A frontage run's row stands [`STREET_INSET_MM`] inside it (the offset rounded to the
///   millimetre per axis, halves away from zero); any other run's on it.
/// - **A corner** (round P13o): a run of edges each under a metre (a curb return's chords,
///   which would lay nothing) between two runs of at least a metre, one of them frontage, that
///   turn left (a convex corner): when both are frontage and the corner of the two rows' outer
///   faces (their lines moved `STREET_INSET_MM - HEDGE_HALF_WIDTH_MM` in) lies strictly inside
///   the plot, the two rows run on to the corner of their lines and meet there; otherwise one
///   street row runs straight from the one row's end to the other's start (a chamfer, under a
///   metre only at corners sharper than about 85 degrees whose return is narrow, where the cut's
///   least piece drops it). Turning right (a concave corner, the outside of a road's bend, round
///   P13u), two street rows meet at the corner of their lines; there is no chamfer.
///
/// `O(n)` for the polygon's `n` edges, and `O(n)` more for each curb return's inside test; no
/// allocation once `scratch` and `out` have grown.
pub fn border_lines(
    polygon: &[Point],
    front: &[bool],
    scratch: &mut BorderScratch,
    out: &mut Vec<BorderLine>,
) {
    lines_into(polygon, front, &mut scratch.edges, &mut scratch.runs, out);
}

fn lines_into(
    polygon: &[Point],
    front: &[bool],
    edges: &mut Vec<usize>,
    runs: &mut Vec<Run>,
    out: &mut Vec<BorderLine>,
) {
    out.clear();
    runs.clear();
    edges.clear();
    let n = polygon.len();
    let end = |i: usize| polygon[(i + 1) % n];
    edges.extend((0..n).filter(|&i| len2(sub(end(i), polygon[i])) > 0));
    let m = edges.len();
    if m == 0 {
        return;
    }
    let short = |i: usize| len2(sub(end(i), polygon[i])) < (LEAST_ROW_MM * LEAST_ROW_MM) as i128;
    // whether the `k`-th edge of length goes on from the one before it in one line
    let in_line = |k: usize| {
        let (p, q) = (edges[(k + m - 1) % m], edges[k]);
        let (u, v, w) = (polygon[p], polygon[q], end(q));
        let e = sub(w, u);
        let c = cross(e, sub(v, u));
        m > 2 && front[p] == front[q] && c * c <= 2 * len2(e) && dot(sub(v, u), sub(w, v)) > 0
    };
    // whether it joins the row before it: a piece under a metre in line with the edge before it,
    // or the edge after such a piece that had no edge in line before it
    let back = |k: usize| in_line(k) && short(edges[k]);
    let runs_on = |k: usize| {
        let p = (k + m - 1) % m;
        back(k) || (in_line(k) && short(edges[p]) && !back(p))
    };
    let first = (0..n).min_by_key(|&i| polygon[i]).unwrap_or(0);
    let mut k0 = edges.iter().position(|&i| i >= first).unwrap_or(0);
    let merging = !(0..m).all(runs_on);
    while merging && runs_on(k0) {
        k0 = (k0 + m - 1) % m;
    }
    let mut k = 0;
    while k < m {
        let start = edges[(k0 + k) % m];
        let mut last = start;
        k += 1;
        while k < m && merging && runs_on((k0 + k) % m) {
            last = edges[(k0 + k) % m];
            k += 1;
        }
        let (a, b) = (polygon[start], end(last));
        let street = front[start];
        let off = if street {
            inset(sub(b, a), STREET_INSET_MM)
        } else {
            [0, 0]
        };
        runs.push(Run {
            a,
            b,
            from: add(a, off),
            to: add(b, off),
            street,
            edges: (start, (last + n - start) % n + 1),
            kept: true,
        });
    }
    let r = runs.len();
    for i in 0..r {
        if !runs[i].long() {
            continue;
        }
        let mut j = (i + 1) % r;
        while j != i && !runs[j].long() {
            j = (j + 1) % r;
        }
        // a chamfer laid at an earlier corner is long, and the runs after it are gone
        let first_short = (i + 1) % r;
        if j != first_short && j != i && runs[first_short].kept {
            corner(polygon, runs, i, first_short, j);
        }
    }
    out.extend(runs.iter().filter(|run| run.kept).map(|run| BorderLine {
        from: run.from,
        to: run.to,
        street: run.street,
        edges: run.edges,
    }));
}

// The corner rule (`border_lines`): the short runs `s..j` (cyclically) between the long runs
// `i` and `j`. `O(n)` for the inside test.
fn corner(polygon: &[Point], runs: &mut [Run], i: usize, s: usize, j: usize) {
    let r = runs.len();
    let (a, c) = (runs[i], runs[j]);
    let (da, dc) = (sub(a.b, a.a), sub(c.b, c.a));
    let turn = cross(da, dc);
    if !a.street && !c.street {
        step(polygon, runs, i, s, j);
        return;
    }
    // a concave corner (round P13u: the outside of a road's bend, the return bulging into the
    // plot) takes the meeting of two street rows alone; a chamfer there would cut across the
    // return into the road, so a side line beside it keeps its gap
    if turn == 0 || (turn < 0 && !(a.street && c.street)) {
        return;
    }
    let shorts = (j + r - s) % r;
    let drop = |runs: &mut [Run], from: usize| {
        for k in from..shorts {
            runs[(s + k) % r].kept = false;
        }
    };
    // two street rows: the corner of their outer faces, then of their lines
    let face = STREET_INSET_MM - HEDGE_HALF_WIDTH_MM;
    let outer = (a.street && c.street)
        .then(|| meet(add(a.a, inset(da, face)), da, add(c.a, inset(dc, face)), dc))
        .flatten();
    if outer.is_some_and(|p| point_in_polygon(polygon, p) == Place::Inside)
        && let Some(x) = meet(a.from, da, c.from, dc)
        && ahead(a.from, x, da)
        && ahead(x, c.to, dc)
    {
        runs[i].to = x;
        runs[j].from = x;
        drop(runs, 0);
        return;
    }
    if turn < 0 {
        return;
    }
    // the chamfer: one street row from the one row's end to the other's start, standing for
    // the short edges from the first's to the last's
    let last = (j + r - 1) % r;
    let n = polygon.len();
    let (first, end) = (runs[s].edges.0, runs[last].edges.0 + runs[last].edges.1);
    runs[s] = Run {
        a: runs[s].a,
        b: runs[last].b,
        from: a.to,
        to: c.from,
        street: true,
        edges: (first, (end + n - first) % n),
        kept: true,
    };
    drop(runs, 1);
}

// A step (round B2, `PARCEL-31`): the short runs `s..j` (cyclically) between two long runs `i`
// and `j` that are no street rows and turn left, as a corner parcel's side line, square to one
// street, meets its rear, square to the other, by a step under a metre at a street corner under
// 90 degrees. The two rows run on, or stop, to the corner of their lines when it lies on the
// plot (inside or on its outline), ahead of the first row's start and short of the second's end;
// the short runs lay nothing. Otherwise nothing changes. `O(n)` for the inside test.
fn step(polygon: &[Point], runs: &mut [Run], i: usize, s: usize, j: usize) {
    let r = runs.len();
    let (a, c) = (runs[i], runs[j]);
    let (da, dc) = (sub(a.b, a.a), sub(c.b, c.a));
    if cross(da, dc) <= 0 {
        return;
    }
    let Some(x) = meet(a.from, da, c.from, dc) else {
        return;
    };
    if !ahead(a.from, x, da)
        || !ahead(x, c.to, dc)
        || point_in_polygon(polygon, x) == Place::Outside
    {
        return;
    }
    runs[i].to = x;
    runs[j].from = x;
    for k in 0..(j + r - s) % r {
        runs[(s + k) % r].kept = false;
    }
}

/// The border stretches of the plot `polygon` (counter-clockwise, `front[i]` saying edge `i` is
/// frontage) of built id `id`, given its built neighbours with generated plots, written into
/// `out` (cleared): each of [`border_lines`] in its order,
///
/// - a street line: one stretch, joined at both ends;
/// - any other line: stretches on it, less each stretch where an edge of a neighbour of lower id
///   lies on the same line (both its ends within the lattice rounding, `cross^2 <= 2 |e|^2`)
///   running the other way: the overlap of the two. Ends are rounded to the nearest millimetre.
///
/// `O(n k + s log s)` for the plot's `n` edges, the neighbours' `k` edges and `s` overlaps, and
/// [`border_lines`]' cost; no allocation once `out` and `scratch` have grown.
pub fn border_stretches(
    polygon: &[Point],
    front: &[bool],
    id: u64,
    neighbours: &[Neighbour<'_>],
    scratch: &mut BorderScratch,
    out: &mut Vec<BorderStretch>,
) {
    let mut lines = std::mem::take(&mut scratch.lines);
    lines_into(
        polygon,
        front,
        &mut scratch.edges,
        &mut scratch.runs,
        &mut lines,
    );
    stretches_of(&lines, id, false, neighbours, &mut scratch.taken, out);
    scratch.lines = lines;
}

/// The fence's stretches (round P13v): [`border_lines`], then where a street row and a side or
/// rear row meet at a polygon vertex they run on, or stop, to the corner of their lines (the
/// side row's piece between the vertex and the street row, which a hedge's joint closes, would
/// stand as a stub toward the sidewalk), when that corner lies strictly inside the side row and
/// ahead on the street row; then [`border_stretches`]' rule for a plot of `id` whose border is
/// the fence: a stretch is left only to a fenced neighbour of lower id. `O(n k + s log s)` as
/// [`border_stretches`].
pub fn fence_stretches(
    polygon: &[Point],
    front: &[bool],
    id: u64,
    neighbours: &[Neighbour<'_>],
    scratch: &mut BorderScratch,
    out: &mut Vec<BorderStretch>,
) {
    let mut lines = std::mem::take(&mut scratch.lines);
    lines_into(
        polygon,
        front,
        &mut scratch.edges,
        &mut scratch.runs,
        &mut lines,
    );
    let n = lines.len();
    for i in 0..n {
        let j = (i + 1) % n;
        let (a, b) = (lines[i], lines[j]);
        if n < 2 || a.street == b.street || a.to == b.from {
            continue;
        }
        let (da, db) = (sub(a.to, a.from), sub(b.to, b.from));
        let Some(x) = meet(a.from, da, b.from, db) else {
            continue;
        };
        let fits = if a.street {
            ahead(a.from, x, da) && ahead(b.from, x, db) && ahead(x, b.to, db)
        } else {
            ahead(a.from, x, da) && ahead(x, a.to, da) && ahead(x, b.to, db)
        };
        if fits {
            lines[i].to = x;
            lines[j].from = x;
        }
    }
    stretches_of(&lines, id, true, neighbours, &mut scratch.taken, out);
    scratch.lines = lines;
}

// The stretches of `lines` for the plot of `id` (fenced or not) against its `neighbours`: a
// street line whole; any other line less each overlap with an edge of a neighbour that takes
// it, on the same line running the other way. A hedge plot leaves a line to a fenced
// neighbour or to one of lower id; a fenced plot only to a fenced neighbour of lower id.
fn stretches_of(
    lines: &[BorderLine],
    id: u64,
    fenced: bool,
    neighbours: &[Neighbour<'_>],
    taken: &mut Vec<(i128, i128)>,
    out: &mut Vec<BorderStretch>,
) {
    out.clear();
    let takes = |nb: &&Neighbour<'_>| {
        if fenced {
            nb.fenced && nb.id < id
        } else {
            nb.fenced || nb.id < id
        }
    };
    for line in lines {
        let (a, b) = (line.from, line.to);
        if line.street {
            out.push(BorderStretch {
                from: a,
                to: b,
                join_from: true,
                join_to: true,
                street: true,
            });
            continue;
        }
        let e = sub(b, a);
        let l2 = len2(e);
        taken.clear();
        let on_line = |p: Point| {
            let c = cross(e, sub(p, a));
            c * c <= 2 * l2
        };
        for nb in neighbours.iter().filter(takes) {
            let m = nb.polygon.len();
            // a fenced neighbour's line counts across the land uses' 5 mm seam too (20.3), so
            // no hedge or second fence stands 5 mm beside its fence (round P13v)
            let near = |p: Point| {
                let c = cross(e, sub(p, a));
                c * c <= SEAM_MM * SEAM_MM * l2
            };
            for k in 0..m {
                let (c, d) = (nb.polygon[k], nb.polygon[(k + 1) % m]);
                let held = if nb.fenced {
                    near(c) && near(d)
                } else {
                    on_line(c) && on_line(d)
                };
                if dot(sub(d, c), e) >= 0 || !held {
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
        // the line's point at t / l2, rounded to the nearest millimetre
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
/// their rows stand 750 mm in (a return's chords under a metre lay no row of their own: the
/// corner rule of [`border_lines`] closes the corner). Read from the roads as they stand, not
/// saved. Adopt the book first. `O(b (s + n s))` for the `b` blocks under the polygon, their `s`
/// outline edges and the polygon's `n` vertices, at a placement only.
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

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(polygon: &[Point], front: &[bool]) -> Vec<BorderLine> {
        let mut out = Vec::new();
        border_lines(polygon, front, &mut BorderScratch::default(), &mut out);
        out
    }

    // The painted town's house-block corner parcel (round P13o, the user's first picture): a
    // square street corner whose sidewalk's back edge rounds with a 2 m return of four chords
    // of about 0.78 m, the east street edge 0 and the north street edge 5.
    const SQUARE: [Point; 8] = [
        [-55000, -79112],
        [-55000, -57000],
        [-55081, -56437],
        [-55489, -55690],
        [-56169, -55181],
        [-57000, -55000],
        [-99995, -55000],
        [-99995, -79112],
    ];

    // A corner of two street edges meeting at `angle` degrees, its sidewalk's back edge rounded
    // with a return of radius `r` mm in `chords` chords: the street along x into the corner at
    // the origin, the other leaving it, and a side line closing the wedge. Its frontage.
    fn wedge(angle: f64, r: f64, chords: usize) -> (Vec<Point>, Vec<bool>) {
        let half = (angle / 2.0).to_radians();
        let d = r / half.tan();
        let turn = std::f64::consts::PI - angle.to_radians();
        let out_dir = [turn.cos(), turn.sin()];
        let at = |p: [f64; 2]| [p[0].round() as i64, p[1].round() as i64];
        let mut polygon = vec![at([-40_000.0, 0.0])];
        // the arc's centre lies `r` left of the tangent point on the street along x
        for k in 0..=chords {
            let a = -std::f64::consts::FRAC_PI_2 + turn * k as f64 / chords as f64;
            polygon.push(at([-d + r * a.cos(), r + r * a.sin()]));
        }
        let far = 30_000.0 + d;
        polygon.push(at([-d + out_dir[0] * far + d, out_dir[1] * far]));
        let mut front = vec![true; polygon.len()];
        *front.last_mut().unwrap() = false;
        (polygon, front)
    }

    #[test]
    fn a_square_corner_with_a_two_metre_return_is_closed_by_a_chamfer() {
        let mut front = [false; 8];
        front[..6].fill(true);
        let out = lines(&SQUARE, &front);
        // the chords lay no row of their own: one chamfer from the east row's end to the north
        // row's start, standing for edges 1 to 4
        let by = |edge: usize| *out.iter().find(|l| l.edges.0 == edge).unwrap();
        assert_eq!(out.len(), 5, "{out:?}");
        assert_eq!((by(0).from, by(0).to), ([-55750, -79112], [-55750, -57000]));
        assert_eq!(
            by(1),
            BorderLine {
                from: [-55750, -57000],
                to: [-57000, -55750],
                street: true,
                edges: (1, 4),
            }
        );
        assert_eq!((by(5).from, by(5).to), ([-57000, -55750], [-99995, -55750]));
        // its outer faces' corner, 450 mm in from both street lines, lies 0.19 m past the
        // return: a square corner would stand on the sidewalk
        assert_eq!(point_in_polygon(&SQUARE, [-55450, -55450]), Place::Outside);
    }

    #[test]
    fn a_narrow_return_lets_the_rows_meet_at_their_corner() {
        // a 1 m return: the outer faces' corner lies inside, the rows meet 750 mm in from both
        let (polygon, front) = wedge(90.0, 1_000.0, 4);
        let out = lines(&polygon, &front);
        assert_eq!(out.len(), 3, "{out:?}");
        assert_eq!(out[0].to, [-750, 750]);
        assert_eq!(out[1].from, [-750, 750]);
        assert!(out[0].street && out[1].street && !out[2].street);
    }

    #[test]
    fn an_acute_corner_meets_when_narrow_and_is_chamfered_when_wide() {
        for (r, meets) in [(500.0, true), (2_000.0, false), (5_000.0, false)] {
            let (polygon, front) = wedge(60.0, r, 16);
            let out = lines(&polygon, &front);
            let first = polygon.len() - 1;
            if meets {
                assert_eq!(out.len(), 3, "{r}: {out:?}");
                assert_eq!(out[0].to, out[1].from);
                // the corner of the two lines 750 mm in: 1.5 m from the corner on the bisector
                let x = out[0].to;
                assert_eq!(x[1], 750);
                assert!((x[0] as f64 + 750.0 * 3f64.sqrt()).abs() <= 1.0, "{x:?}");
            } else {
                assert_eq!(out.len(), 4, "{r}: {out:?}");
                assert_eq!((out[1].from, out[1].to), (out[0].to, out[2].from));
                assert_eq!(out[1].edges, (1, 16), "{r}");
            }
            assert_eq!(out.last().unwrap().edges, (first, 1));
        }
    }

    #[test]
    fn a_return_between_a_street_and_a_side_line_is_chamfered() {
        // the north street gone (round P13k's road test): the chords and edge 5 side lines
        let mut front = [false; 8];
        front[0] = true;
        let out = lines(&SQUARE, &front);
        let by = |edge: usize| *out.iter().find(|l| l.edges.0 == edge).unwrap();
        assert_eq!(out.len(), 5, "{out:?}");
        assert_eq!((by(1).from, by(1).to), ([-55750, -57000], [-57000, -55000]));
        assert_eq!((by(5).from, by(5).to), ([-57000, -55000], [-99995, -55000]));
    }

    #[test]
    fn a_seam_piece_in_line_is_part_of_the_row_before_it() {
        // round P13n's food factory plot: 10 mm and 5 mm seam pieces after edges in line; the
        // 1.202 m edge between two in line stays its own row (round P13k)
        let polygon: [Point; 9] = [
            [134500, -180000],
            [195000, -180000],
            [195000, -30000],
            [170005, -30000],
            [170005, -65495],
            [170005, -65505],
            [135707, -65505],
            [134505, -65505],
            [134500, -65505],
        ];
        let out = lines(&polygon, &[false; 9]);
        let ends: Vec<(Point, Point, (usize, usize))> =
            out.iter().map(|l| (l.from, l.to, l.edges)).collect();
        assert_eq!(
            ends,
            vec![
                ([134500, -180000], [195000, -180000], (0, 1)),
                ([195000, -180000], [195000, -30000], (1, 1)),
                ([195000, -30000], [170005, -30000], (2, 1)),
                ([170005, -30000], [170005, -65505], (3, 2)),
                ([170005, -65505], [135707, -65505], (5, 1)),
                ([135707, -65505], [134500, -65505], (6, 2)),
                ([134500, -65505], [134500, -180000], (8, 1)),
            ]
        );
        // a piece in line at the polygon's start joins the edge after it
        let rotated: Vec<Point> = (0..9).map(|k| polygon[(k + 7) % 9]).collect();
        let out = lines(&rotated, &[false; 9]);
        assert!(
            out.iter()
                .any(|l| l.from == [135707, -65505] && l.to == [134500, -65505])
        );
    }
}
