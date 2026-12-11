// SPDX-License-Identifier: GPL-3.0-or-later

//! A street corner's land across a world cell line (round CL2, `docs/parcels.md` section 3.5,
//! step 3, "The corner's land"; decision 51 of 3.14).
//!
//! **A corner across a line.** A street side `X` of large land's curb whose run starts at a
//! street corner in one cell `Q` (after one or more curb return edges that follow a street side
//! `C`) and goes on over a line of `Q` into the cell `N` beside it, or the same the other way
//! round (`X` comes from `N` and ends at the corner). Within one cell the land of `C` and `X` at
//! the corner would be one block; decision 39 gives the land of `C`'s band that lies in `N` and
//! that `X`'s aprons in `N` reach to `N`, which notches the corner's block.
//!
//! **The corner's land** is what `X`'s aprons in `N` reach within the corner's shapes `K` (the
//! aprons of `C`'s run and of the curb return in `Q`, and `C`'s last edge's apron produced
//! through the corner by the apron's depth, as a curb return beside a land edge is cut, 3.5
//! step 2) and within the apron's depth of the line. It goes to `Q`, unless another street
//! reaches it: when the convex hull of any other shape (one of `N`'s curb that is not `X`'s,
//! or one of any cell but `Q`), or the land of another cell's corner, shares area within `N`
//! with that land widened by [`CORNER_SEAM_MM`], the corner gives nothing and decision 39
//! decides as before. The aprons of `X` near the corner that lean back over the line into `Q`
//! (decision 41's wedge of an askew crossing) are the corner's land there too, else the far
//! cell's land in `Q` beside the corner's would be an island in the corner's block; another
//! street's shape that shares area with them in `Q` makes the corner give nothing as well.
//!
//! A function of the curb of `Q`, `N` and the cells round them within the reach: every cell
//! that reads them finds the same corners, the same land and the same answer.

use super::super::geom::sub;
use super::super::types::{EdgeKind, Point};
use super::curb::Stretch;
use super::large::{
    Cell, Near, cell_rectangle, produced_strip, seam_hull_by, widened, widened_by,
};
use super::overlay::difference;
use super::{APRON_DEPTH_MM, WorldFrame};

/// How far a corner's land is widened where the far cell takes it out of its own land, and how
/// near another street's shape may come before the corner gives nothing: more than the overlay's
/// rounding twice over and the lattice rounding of the land's vertices, so that the corner's
/// block, made in one cell, and the far cell's, made in another, share no area.
pub(super) const CORNER_SEAM_MM: i64 = 4;

/// How far the crossing side's aprons are widened where the corner's cell takes them out
/// beside its corner's land: they are cut by the corner's shapes in an overlay of their own
/// first, which rounds once more than the plain take-out (3.5 step 3, "The seam").
pub(super) const CORNER_TAKE_OUT_MM: i64 = 3;

/// One corner across a line, as one cell reads it: indices are into that cell's [`Near`].
pub(super) struct Corner {
    /// The corner's cell.
    pub(super) q: Cell,
    /// The cell across the line.
    pub(super) n: Cell,
    /// The stretch of `q` that holds the corner.
    s: u32,
    /// The edges of `s` whose shapes are the corner's: `C`'s run and the curb return.
    k_edges: std::ops::Range<usize>,
    /// The stretch of `n` the crossing side runs in.
    pub(super) t: u32,
    /// The crossing side's run in `t`.
    pub(super) x_run: u32,
    /// Where the crossing side crosses the line.
    pub(super) crossing: Point,
    /// `C`'s edge at the corner, its apron produced through the corner.
    strip: Vec<Point>,
    /// The corner's shapes: those of the edges `k_edges` of `s`, and the strip.
    pub(super) k: Vec<Vec<Point>>,
    /// The corner's land: convex pieces, each the hull of the rounded vertices of one corner
    /// shape, one apron of the crossing side and the band within the reach of the line.
    pub(super) pieces: Vec<Vec<Point>>,
    /// The pieces widened by [`CORNER_SEAM_MM`] (one along the world's axes as it is).
    pub(super) widened: Vec<Vec<Point>>,
    /// The crossing side's aprons near the corner within the corner's cell: where one leans
    /// back over the line (decision 41's wedge of an askew crossing) its land there is the
    /// corner's too, else the far cell's land in it would be an island in the corner's block.
    pub(super) back: Vec<Vec<Point>>,
    /// `back` widened as `widened`.
    pub(super) back_widened: Vec<Vec<Point>>,
    /// Another street reaches the land: the corner gives nothing.
    pub(super) void: bool,
}

impl Corner {
    /// Whether the box of `shape` meets the box of the corner's shapes: an apron of the
    /// crossing side that the corner's cell takes out cut by them. `O(k)` for the corner's
    /// shapes.
    pub(super) fn near(&self, shape: &[Point]) -> bool {
        let b = bounds(shape);
        self.k.iter().any(|k| meet_boxes(&b, &bounds(k)))
    }
}

/// The shapes of one curb edge: its stretch and edge in the cell's [`Near`], and each shape.
pub(super) struct EdgeShapes {
    pub(super) s: u32,
    pub(super) e: u32,
    pub(super) shapes: Vec<Vec<Point>>,
}

/// What lays the shapes of curb edge `e` of stretch `s` into `out` (see [`corners`]).
pub(super) type EdgeShapesOf<'a> = dyn Fn(u32, usize, &mut Vec<Vec<Point>>) + 'a;

/// Every corner across a line that the stretches of `near` show (`cell_of` the cell of each),
/// with its land and whether it gives it, or nothing when there is none. `edge_shapes` lays the
/// shapes of a curb edge: [`Near::edge_shapes`] for large land; the zoned shapes of the edge
/// for the fall-back of a zoned block over the bound (section 20.32, rule 7), which reads the
/// zoned curb only. `at_corner` says whether the street edge of a corner's side `C` at the curb
/// return is zoned up to the return (at its end, or at its start where `true` is given): a
/// corner whose `C` is not gives nothing (always `true` for large land, where every street
/// lays its land). `shapes` are the shapes of every curb edge the cell reads, made on the first
/// corner found. `O(s r)` for the `s` stretches and the curb return edges walked, then for each
/// corner `O(k x)` convex meets of its `k` corner shapes and the `x` aprons of its crossing
/// side, and `O(p a)` for its `p` pieces against the `a` shapes near them.
pub(super) fn corners(
    near: &Near,
    cell_of: &[Cell],
    world: &WorldFrame,
    edge_shapes: &EdgeShapesOf,
    at_corner: &dyn Fn((u32, usize), bool) -> bool,
    shapes: &mut Vec<EdgeShapes>,
) -> Vec<Corner> {
    let mut found = Vec::new();
    for s in 0..near.stretches.len() {
        let st = near.stretches[s];
        if st.closed || st.edges.is_empty() {
            continue;
        }
        // the crossing side leaves the corner's cell at the stretch's end, or comes in at its
        // start
        if let Some(t) = near.follower[s] {
            found.extend(corner_at(near, cell_of, s as u32, t, true, at_corner));
        }
        if let Some(t) = near.leader(s as u32) {
            found.extend(corner_at(near, cell_of, s as u32, t, false, at_corner));
        }
    }
    // a corner whose shapes come nowhere near the band across the line has no land there
    found.retain(|c| {
        let st = near.stretches[c.s as usize];
        let reach = (c.strip.iter())
            .chain(&st.points[c.k_edges.start..=c.k_edges.end])
            .fold(bounds(&c.strip), |b, p| {
                [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])]
            });
        let d = APRON_DEPTH_MM;
        let grown = [reach[0] - d, reach[1] - d, reach[2] + d, reach[3] + d];
        meet_boxes(&grown, &bounds(&band(c.q, c.n, world)))
    });
    if found.is_empty() {
        return found;
    }
    for (s, st) in near.stretches.iter().enumerate() {
        for e in 0..st.edges.len() {
            let mut out = Vec::new();
            edge_shapes(s as u32, e, &mut out);
            shapes.push(EdgeShapes {
                s: s as u32,
                e: e as u32,
                shapes: out,
            });
        }
    }
    let run_of = |s: u32, e: u32| near.stretches[s as usize].edges[e as usize].run;
    for c in &mut found {
        let band = band(c.q, c.n, world);
        c.k = (shapes.iter())
            .filter(|x| x.s == c.s && c.k_edges.contains(&(x.e as usize)))
            .flat_map(|x| x.shapes.iter().cloned())
            .chain(std::iter::once(c.strip.clone()))
            .collect();
        let xshapes: Vec<Vec<Point>> = (shapes.iter())
            .filter(|x| x.s == c.t && run_of(x.s, x.e) == c.x_run)
            .flat_map(|x| x.shapes.iter().map(|p| seam_hull_by(p, 0)))
            .collect();
        let mut points = Vec::new();
        // an exact piece whose every edge runs along a world axis needs no seam
        let widen = |piece: &[Point], exact: bool| {
            if exact {
                widened_by(piece, CORNER_SEAM_MM)
            } else {
                seam_hull_by(piece, CORNER_SEAM_MM)
            }
        };
        for k in &c.k {
            let k = seam_hull_by(k, 0);
            for x in &xshapes {
                let exact = convex_meet(&[&k, x, &band], &mut points);
                let piece = seam_hull_by(&points, 0);
                if piece.len() >= 3 {
                    c.widened.push(widen(&piece, exact));
                    c.pieces.push(piece);
                }
            }
        }
        let r = cell_rectangle(c.q, world);
        let own = [[r[0], r[1]], [r[2], r[1]], [r[2], r[3]], [r[0], r[3]]];
        let near_x: Vec<&Vec<Point>> = xshapes.iter().filter(|x| c.near(x)).collect();
        for x in near_x {
            let exact = convex_meet(&[x, &own], &mut points);
            let piece = seam_hull_by(&points, 0);
            if piece.len() >= 3 {
                c.back_widened.push(widen(&piece, exact));
                c.back.push(piece);
            }
        }
    }
    // Another street: any shape not of the corner's cell and not of the crossing side, and the
    // land of another cell's corner, in the far cell or leaning back into the corner's.
    let cells: Vec<Cell> = shapes.iter().map(|x| cell_of[x.s as usize]).collect();
    let mut hull = Vec::new();
    let rect_of = |cell: Cell| {
        let r = cell_rectangle(cell, world);
        [[r[0], r[1]], [r[2], r[1]], [r[2], r[3]], [r[0], r[3]]]
    };
    // whether two convex shapes share area within a cell's rectangle: touching is not reaching
    let share = |a: &[Point], b: &[Point], rect: &[Point]| {
        let mut points = Vec::new();
        convex_meet(&[a, b, rect], &mut points);
        seam_hull_by(&points, 0).len() >= 3
    };
    for i in 0..found.len() {
        let c = &found[i];
        // the corner's land, widened, with the rectangle of the cell it lies in: the pieces in
        // the far cell, the crossing side's aprons leaning back in the corner's own
        let (far, own) = (rect_of(c.n), rect_of(c.q));
        let land: Vec<(&Vec<Point>, &[Point; 4])> = (c.widened.iter().map(|w| (w, &far)))
            .chain(c.back_widened.iter().map(|w| (w, &own)))
            .collect();
        let boxes: Vec<[i64; 4]> = land.iter().map(|(w, _)| bounds(w)).collect();
        let mut void = false;
        'shapes: for (x, &cell) in shapes.iter().zip(&cells) {
            if cell == c.q || (x.s == c.t && run_of(x.s, x.e) == c.x_run) {
                continue;
            }
            for shape in &x.shapes {
                let b = bounds(shape);
                for ((w, rect), wb) in land.iter().zip(&boxes) {
                    if meet_boxes(&b, wb) {
                        hull.clear();
                        hull.extend(seam_hull_by(shape, 0));
                        if share(&hull, w, *rect) {
                            void = true;
                            break 'shapes;
                        }
                    }
                }
            }
        }
        if !void {
            // another cell's corner whose land shares area with this one's in either cell
            void = found.iter().enumerate().any(|(j, other)| {
                let theirs = |cell: Cell| -> &[Vec<Point>] {
                    if other.n == cell {
                        &other.widened
                    } else if other.q == cell {
                        &other.back_widened
                    } else {
                        &[]
                    }
                };
                j != i
                    && other.q != c.q
                    && ((theirs(c.n).iter()).any(|o| c.widened.iter().any(|w| share(o, w, &far)))
                        || (theirs(c.q).iter())
                            .any(|o| c.back_widened.iter().any(|w| share(o, w, &own))))
            });
        }
        found[i].void = void || found[i].pieces.is_empty();
    }
    found
}

/// The corners' land that the cell `cell` reaches in the cell `c` besides its own shapes, in
/// the order its maker takes them: the land of its corners that lies in `c`, then, where `c` is
/// its own cell, the crossing sides' aprons that lean back beside its corners' land. `corners`
/// are the corners the cell takes part in, none void. `O(p)` for their pieces.
pub(super) fn reach_in(corners: &[Corner], cell: Cell, c: Cell) -> Vec<Vec<Point>> {
    let taking = (corners.iter())
        .filter(|k| k.q == cell && k.n == c)
        .flat_map(|k| k.pieces.iter().cloned());
    let back = (corners.iter())
        .filter(|k| c == cell && k.q == cell)
        .flat_map(|k| k.back.iter().cloned());
    taking.chain(back).collect()
}

/// What the cell `cell` takes out of its land in the cell `c` for the corners, pushed onto
/// `clip`. In its own cell: the land of a corner of a cell round it, widened by the seam. In a
/// cell round it: each shape of `others` (the shapes of `c` and of the cells less than `cell`
/// that meet `c`, each with the curb edge of `near` that laid it, if one did) widened by 3.5's
/// seam, but the crossing side's shapes of a corner of ours near the corner's shapes, which are
/// cut by those shapes first and widened by [`CORNER_TAKE_OUT_MM`]; and the aprons of our
/// crossing sides that lean back into the cell of a corner there. `None` when an overlay finds
/// its input out of range. `O(o k)` for the `o` shapes against the `k` corners, and one overlay
/// per corner of ours in `c`.
pub(super) fn take_out<'a>(
    corners: &[Corner],
    near: &Near,
    (cell, c): (Cell, Cell),
    origin: Point,
    others: impl Iterator<Item = (Option<(u32, usize)>, &'a [Point])>,
    clip: &mut Vec<Vec<Point>>,
) -> Option<()> {
    if c == cell {
        for k in corners.iter().filter(|k| k.n == cell) {
            clip.extend(k.widened.iter().cloned());
        }
        return Some(());
    }
    let taking: Vec<&Corner> = (corners.iter())
        .filter(|k| k.q == cell && k.n == c)
        .collect();
    let crossing = |(t, e): (u32, usize), shape: &[Point]| {
        let run = near.stretches[t as usize].edges[e].run;
        (taking.iter()).find(|k| k.t == t && k.x_run == run && k.near(shape))
    };
    let mut beside: Vec<(&Corner, Vec<Point>)> = Vec::new();
    for (at, shape) in others {
        match at.and_then(|at| crossing(at, shape)) {
            Some(k) => beside.push((k, widened_by(shape, CORNER_TAKE_OUT_MM))),
            None => clip.push(widened(shape)),
        }
    }
    for k in &taking {
        let x: Vec<Vec<Point>> = (beside.iter())
            .filter(|(b, _)| std::ptr::eq(*b, *k))
            .map(|(_, shape)| shape.clone())
            .collect();
        if x.is_empty() {
            continue;
        }
        let cut = difference(origin, &x, &k.k)?;
        clip.extend(cut.into_iter().flat_map(|s| std::iter::once(s.outer).chain(s.holes)));
    }
    for k in corners.iter().filter(|k| k.n == cell && k.q == c) {
        clip.extend(k.back_widened.iter().cloned());
    }
    Some(())
}

// The corner at stretch `s`'s end (`leaves`: its last run goes on into stretch `t` across a
// line) or at its start (its first run comes from `t`), if there is one.
fn corner_at(
    near: &Near,
    cell_of: &[Cell],
    s: u32,
    t: u32,
    leaves: bool,
    at_corner: &dyn Fn((u32, usize), bool) -> bool,
) -> Option<Corner> {
    let (q, n) = (cell_of[s as usize], cell_of[t as usize]);
    if (q.0 - n.0).abs() + (q.1 - n.1).abs() != 1 {
        return None;
    }
    let (st, tt): (&Stretch, &Stretch) = (near.stretches[s as usize], near.stretches[t as usize]);
    let m = st.edges.len();
    let street = |e: &super::curb::CurbEdge| e.kind == EdgeKind::Street;
    // the crossing side's edge at the line, and the edge of `t` beside it
    let (at_line, across) = if leaves {
        (m - 1, 0)
    } else {
        (0, tt.edges.len() - 1)
    };
    if !street(&st.edges[at_line]) || !street(&tt.edges[across]) {
        return None;
    }
    let run = st.edges[at_line].run;
    // walk from the crossing side's run over the curb return to the corner side `C`
    let step = |e: usize| -> Option<usize> {
        if leaves {
            e.checked_sub(1)
        } else {
            (e + 1 < m).then_some(e + 1)
        }
    };
    let mut e = at_line;
    while st.edges[e].run == run {
        e = step(e)?;
    }
    if st.edges[e].kind != EdgeKind::CurbReturn {
        return None;
    }
    let first_return = e;
    while st.edges[e].kind == EdgeKind::CurbReturn {
        e = step(e)?;
    }
    if !street(&st.edges[e]) {
        return None;
    }
    let c_edge = e;
    // `C` before the return ends there; after it, starts there
    if !at_corner((s, c_edge), !leaves) {
        return None;
    }
    let c_run = st.edges[e].run;
    let mut c_end = e;
    while let Some(next) = step(c_end).filter(|&x| st.edges[x].run == c_run) {
        c_end = next;
    }
    let k_edges = if leaves {
        c_end..first_return + 1
    } else {
        first_return..c_end + 1
    };
    let (a, b) = (st.points[c_edge], st.end(c_edge));
    Some(Corner {
        q,
        n,
        s,
        k_edges,
        t,
        x_run: tt.edges[across].run,
        crossing: if leaves {
            st.points[m]
        } else {
            st.points[0]
        },
        // `C` is before the return when the side leaves: produced on past its end
        strip: produced_strip(a, b, leaves, APRON_DEPTH_MM),
        k: Vec::new(),
        pieces: Vec::new(),
        widened: Vec::new(),
        back: Vec::new(),
        back_widened: Vec::new(),
        void: false,
    })
}

// The part of the far cell `n` within the apron's depth of the line it shares with `q`, as a
// counter-clockwise rectangle.
fn band(q: Cell, n: Cell, world: &WorldFrame) -> Vec<Point> {
    let r = super::large::cell_rectangle(n, world);
    let d = APRON_DEPTH_MM;
    let b = match (n.0 - q.0, n.1 - q.1) {
        (1, _) => [r[0], r[1], (r[0] + d).min(r[2]), r[3]],
        (-1, _) => [(r[2] - d).max(r[0]), r[1], r[2], r[3]],
        (_, 1) => [r[0], r[1], r[2], (r[1] + d).min(r[3])],
        _ => [r[0], (r[3] - d).max(r[1]), r[2], r[3]],
    };
    vec![[b[0], b[1]], [b[2], b[1]], [b[2], b[3]], [b[0], b[3]]]
}

fn bounds(p: &[Point]) -> [i64; 4] {
    p.iter().fold([i64::MAX, i64::MAX, i64::MIN, i64::MIN], |b, q| {
        [b[0].min(q[0]), b[1].min(q[1]), b[2].max(q[0]), b[3].max(q[1])]
    })
}

fn meet_boxes(a: &[i64; 4], b: &[i64; 4]) -> bool {
    a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
}

/// The vertices of what the convex polygons `polygons` share (each counter-clockwise, as
/// [`seam_hull_by`] gives them; two points stand for the segment between them), each rounded to
/// the nearest lattice point, into `out` (cleared first); empty when they share no point. A
/// vertex of one polygon inside all the others is exact; a crossing of two edges' lines that
/// lies in every polygon is computed as a fraction and tested exactly, then rounded. Integers
/// only, coordinates taken from the first polygon's first vertex. Whether no vertex was
/// rounded. `O(E^3)` for the `E` edges.
pub(super) fn convex_meet(polygons: &[&[Point]], out: &mut Vec<Point>) -> bool {
    out.clear();
    if polygons.iter().any(|p| p.is_empty()) {
        return true;
    }
    let mut exact = true;
    let o = polygons[0][0];
    let local = |p: Point| [i128::from(p[0] - o[0]), i128::from(p[1] - o[1])];
    // every edge as its start and direction, local
    let mut lines: Vec<([i128; 2], [i128; 2])> = Vec::new();
    for p in polygons {
        let n = p.len();
        if n == 1 {
            // a single point: the polygon is that point, two opposite edges of no length
            continue;
        }
        for i in 0..n {
            let (a, b) = (p[i], p[(i + 1) % n]);
            if a != b {
                let d = sub(b, a);
                lines.push((local(a), [i128::from(d[0]), i128::from(d[1])]));
            }
        }
    }
    // `p / den` (den > 0) lies on the left of or on every line
    let inside = |p: [i128; 2], den: i128| {
        lines.iter().all(|&(a, d)| {
            let rel = [p[0] - a[0] * den, p[1] - a[1] * den];
            d[0] * rel[1] - d[1] * rel[0] >= 0
        })
    };
    let single: Vec<Point> = (polygons.iter())
        .filter(|p| p.len() == 1)
        .map(|p| p[0])
        .collect();
    for p in polygons.iter().flat_map(|p| p.iter()) {
        if inside(local(*p), 1) && single.iter().all(|s| s == p) {
            out.push(*p);
        }
    }
    for (i, &(a1, d1)) in lines.iter().enumerate() {
        for &(a2, d2) in &lines[i + 1..] {
            let den = d1[0] * d2[1] - d1[1] * d2[0];
            if den == 0 {
                continue;
            }
            let w = [a2[0] - a1[0], a2[1] - a1[1]];
            let mut tn = w[0] * d2[1] - w[1] * d2[0];
            let mut den = den;
            if den < 0 {
                (tn, den) = (-tn, -den);
            }
            let num = [a1[0] * den + d1[0] * tn, a1[1] * den + d1[1] * tn];
            if !inside(num, den) {
                continue;
            }
            let round = |v: i128| {
                let q = (2 * v.abs() + den) / (2 * den);
                (if v < 0 { -q } else { q }) as i64
            };
            let p = [o[0] + round(num[0]), o[1] + round(num[1])];
            if single.iter().all(|s| *s == p) {
                exact &= num[0] % den == 0 && num[1] % den == 0;
                out.push(p);
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    exact
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_squares_meet_in_their_common_square() {
        let a = [[0, 0], [10, 0], [10, 10], [0, 10]];
        let b = [[5, 5], [15, 5], [15, 15], [5, 15]];
        let mut out = Vec::new();
        convex_meet(&[&a, &b], &mut out);
        assert_eq!(out, [[5, 5], [5, 10], [10, 5], [10, 10]]);
        let far = [[20, 20], [30, 20], [30, 30]];
        convex_meet(&[&a, &far], &mut out);
        assert!(out.is_empty());
        // touching at an edge is meeting
        let beside = [[10, 0], [20, 0], [20, 10], [10, 10]];
        convex_meet(&[&a, &beside], &mut out);
        assert_eq!(out, [[10, 0], [10, 10]]);
    }

    #[test]
    fn a_slanted_crossing_is_rounded_to_the_nearest_point() {
        // a triangle cut by a square: its long edge crosses x = 10 at y = 10 / 3
        let tri = [[0, 0], [30, 10], [0, 10]];
        let sq = [[0, 0], [10, 0], [10, 10], [0, 10]];
        let mut out = Vec::new();
        convex_meet(&[&tri, &sq], &mut out);
        assert_eq!(out, [[0, 0], [0, 10], [10, 3], [10, 10]]);
    }
}
