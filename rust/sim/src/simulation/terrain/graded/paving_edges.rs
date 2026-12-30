// SPDX-License-Identifier: GPL-3.0-or-later

//! The pieces a paving's outline is drawn from (`RENDER-108`, `docs/terrain.md` "The exact seam
//! mask"): each side of a surface is a straight piece or a true circular arc, cut where bare
//! ground beyond it begins or ends, with the grass fringe's width at its two ends. The bake
//! names pieces in its texels and the ground shader takes the exact distance to them, so one
//! rule stands in three places: [`EdgePiece::at`] here (`f64`), `cell_piece_at` in
//! `terrain_cells.gdshaderinc` and its `f32` port in `mask_fixtures.rs`. Change all three.

use super::graded_sites::{material_class, polygon_holds};
use super::seams::{SeamAt, segment_at};
use super::tile::Level;
use crate::assets::SiteSurfaceMaterial;
use crate::simulation::buildings::allocator::outline::OutlineRing;

/// The mark a bare piece's code adds to its paving's class: open ground lies beyond it.
pub(super) const BARE_BIT: u8 = 8;
// How far into the paving a sample names a soft piece, metres: the worn band's 1.0 m and the
// 0.5 m square's diagonal. At `GL1` it is more than the band and half the diagonal, and a coarser
// level's `near` is: some corner of a square the band reaches names a piece at every level, so the
// shader looks at the square's list (`paving_lists.rs`).
const SOFT_REACH_M: f64 = 1.75;
// Pieces of a side shorter than this are not made: a stretch's end this near its side's is the
// side's own.
const LEAST_PIECE_M: f64 = 1.0e-3;
// A fringe narrower than this is none: what the arithmetic leaves of 0.
const LEAST_SOFT_M: f64 = 1.0e-6;

/// How far from a piece the samples of `level` name it, metres, over a base of `cell_m` cells:
/// `near` for every piece, one and a half lattice steps, so the four corners of the square a
/// piece's nearest point lies in are within it (their diagonal is 1.42 steps); `soft` for a piece
/// with a grass fringe from a sample on paving.
#[derive(Clone, Copy, Debug)]
pub(super) struct NamingReach {
    pub(super) near: f64,
    pub(super) soft: f64,
}

impl NamingReach {
    pub(super) fn of(level: Level, cell_m: f64) -> Self {
        let near = 1.5 * level.spacing_m(cell_m);
        Self { near, soft: near.max(SOFT_REACH_M) }
    }
}

/// One piece of a paving's edge, the paving on its left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct EdgePiece {
    /// Its two ends, world `[x, z]`.
    pub(super) a: [f64; 2],
    pub(super) b: [f64; 2],
    /// The signed radius of the arc it is, metres, 0 for a straight piece: positive with the
    /// centre on its left, in the paving. The arc is the shorter one between the ends, under half
    /// a circle.
    pub(super) radius: f64,
    /// The grass fringe's width at the two ends, metres, linear between them; 0 a hard edge.
    pub(super) soft: [f64; 2],
    /// The paving's class, plus [`BARE_BIT`] where open ground lies beyond.
    pub(super) code: u8,
}

impl EdgePiece {
    /// What orders pieces, and tells two apart: every value by its bits.
    pub(super) fn key(&self) -> [u64; 8] {
        let [ax, az] = self.a;
        let [bx, bz] = self.b;
        let [sa, sb] = self.soft;
        let [ax, az, bx, bz, radius, sa, sb] =
            [ax, az, bx, bz, self.radius, sa, sb].map(f64::to_bits);
        [ax, az, bx, bz, radius, sa, sb, u64::from(self.code)]
    }

    /// Whether open ground lies beyond it.
    pub(super) fn is_bare(&self) -> bool {
        self.code & BARE_BIT != 0
    }

    /// Whether grass grows in over it.
    pub(super) fn is_soft(&self) -> bool {
        self.soft[0].max(self.soft[1]) > LEAST_SOFT_M
    }

    /// How far from it a sample may name it.
    pub(super) fn reach(&self, reach: NamingReach) -> f64 {
        if self.is_soft() { reach.soft } else { reach.near }
    }

    /// The tangent of a quarter of the arc's angle with the radius's sign, 0 when straight: what
    /// the shader rebuilds the circle from.
    pub(super) fn bend(&self) -> f64 {
        if self.radius == 0.0 {
            return 0.0;
        }
        let (half, r) = (0.5 * chord(self), self.radius.abs());
        half / (r + (r * r - half * half).max(0.0).sqrt()) * self.radius.signum()
    }

    /// The arc's centre, `None` for a straight piece.
    pub(super) fn centre(&self) -> Option<[f64; 2]> {
        arc_centre(self.a, self.b, self.radius)
    }

    /// Its bounding box, `[min_x, min_z, max_x, max_z]`.
    pub(super) fn bounds(&self) -> [f64; 4] {
        let ends = [
            self.a[0].min(self.b[0]),
            self.a[1].min(self.b[1]),
            self.a[0].max(self.b[0]),
            self.a[1].max(self.b[1]),
        ];
        match self.centre() {
            Some(centre) => arc_bounds(ends, self.a, self.b, centre, self.radius),
            None => ends,
        }
    }

    /// The nearest point of the piece to the world point `(x, z)`: of an arc, on the circle along
    /// the spoke inside its sector, else the nearer end. Its distance with the seams' tie-break,
    /// and whether the point lies on the paving's side, by the tangent at an end. O(1).
    pub(super) fn at(&self, x: f64, z: f64) -> (SeamAt, bool) {
        let Some(c) = self.centre() else {
            let inside = cross(self.a, self.b, [x, z]) > 0.0;
            let ([ax, az], [bx, bz]) = (self.a, self.b);
            return (segment_at([ax, 0.0, az], [bx, 0.0, bz], x, z), inside);
        };
        let sign = self.radius.signum();
        let (ca, cb) = (sub(self.a, c), sub(self.b, c));
        let v = [x - c[0], z - c[1]];
        if sign * (ca[0] * v[1] - ca[1] * v[0]) >= 0.0 && sign * (v[0] * cb[1] - v[1] * cb[0]) >= 0.0
        {
            let out = sign * (v[0].hypot(v[1]) - self.radius.abs());
            return (SeamAt::of_line(out.abs(), out.abs()), out < 0.0);
        }
        let (da, db) = (sub([x, z], self.a), sub([x, z], self.b));
        let square = |d: [f64; 2]| d[0] * d[0] + d[1] * d[1];
        let (spoke, w) = if square(da) <= square(db) { (ca, da) } else { (cb, db) };
        let side = sign * (-spoke[1] * w[1] - spoke[0] * w[0]);
        let line = side.abs() / self.radius.abs();
        (SeamAt::of_line(square(w).sqrt(), line), side > 0.0)
    }

    /// The piece as the two row texels of a tile whose origin is `origin` (`residency.rs`
    /// `pack_slot`): `[ax, az, bx, bz]` in the tile's frame, then `[bend, soft_a, soft_b, code]`.
    pub(super) fn row(&self, origin: [f64; 2]) -> [[f32; 4]; 2] {
        let local = |p: [f64; 2]| [0, 1].map(|axis| (p[axis] - origin[axis]) as f32);
        let ([ax, az], [bx, bz]) = (local(self.a), local(self.b));
        let [sa, sb] = self.soft.map(|w| w as f32);
        [[ax, az, bx, bz], [self.bend() as f32, sa, sb, f32::from(self.code)]]
    }
}

/// Appends the pieces of one side from `a` to `b` of signed radius `radius` whose paving has the
/// class `class`: its bare stretches `runs` (`[from, to, soft_a, soft_b]`, metres along it, in
/// order, an arc's one its whole side), and what lies between them. The split points are the
/// side's own points in `f64`, so a cut never moves the line. O(runs).
pub(super) fn push_side_pieces(
    (a, b, radius): ([f64; 2], [f64; 2], f64),
    class: u8,
    runs: impl Iterator<Item = [f64; 4]>,
    mut push: impl FnMut(EdgePiece),
) {
    let whole = EdgePiece { a, b, radius, soft: [0.0; 2], code: class };
    if radius != 0.0 {
        let mut runs = runs;
        let run = runs.next();
        push(run.map_or(whole, |[_, _, soft_a, soft_b]| EdgePiece {
            soft: [soft_a, soft_b],
            code: class + BARE_BIT,
            ..whole
        }));
        return;
    }
    let length = chord(&whole);
    let at = |s: f64| {
        if s <= 0.0 {
            a
        } else if s >= length {
            b
        } else {
            [0, 1].map(|axis| a[axis] + (b[axis] - a[axis]) * (s / length))
        }
    };
    let mut done = 0.0;
    for [from, to, soft_a, soft_b] in runs {
        let from = if from - done > LEAST_PIECE_M {
            push(EdgePiece { a: at(done), b: at(from), ..whole });
            from
        } else {
            done
        };
        let to = if length - to > LEAST_PIECE_M { to } else { length };
        if to > from {
            push(EdgePiece {
                a: at(from),
                b: at(to),
                soft: [soft_a, soft_b],
                code: class + BARE_BIT,
                ..whole
            });
            done = to;
        }
    }
    if done == 0.0 || length > done {
        push(EdgePiece { a: at(done), b, ..whole });
    }
}

// How far from a side's line the other side of a joint may lie, metres: the outlines' `f32`.
const JOINT_M: f64 = 5.0e-3;

/// A surface of a site as its other surfaces' sides see it.
pub(super) struct Cover<'a> {
    /// Its number, its class, its ring with the curved sides, and its box.
    pub(super) surface: u32,
    pub(super) class: u8,
    pub(super) ring: &'a [[f64; 2]],
    pub(super) arcs: &'a [Arc],
    pub(super) bounds: [f64; 4],
}

/// Whether [`cut_under`] may cut the piece under another surface of `class` in the box `bounds`:
/// it is straight, meets the box, and is of the class or bare. `O(1)`.
pub(super) fn may_lie_under(piece: &EdgePiece, class: u8, bounds: [f64; 4]) -> bool {
    let ([ax, az], [bx, bz]) = (piece.a, piece.b);
    piece.radius == 0.0
        && (piece.is_bare() || piece.code == class)
        && ax.min(bx) < bounds[2]
        && ax.max(bx) > bounds[0]
        && az.min(bz) < bounds[3]
        && az.max(bz) > bounds[1]
}

/// Cuts from `pieces`, each with its surface, what lies under `cover`: the stretches of another
/// surface's straight pieces inside its ring, deeper than a joint's two sides lie apart. Where the
/// two are of one class the ground there is the same paving on both sides, so such a line draws
/// nothing, but it would be the nearest piece to that ground and turn it to open; where they are
/// not, it is no bare edge. Two surfaces that overlap leave such stretches, and so does a bare one
/// that runs a little under the next surface. `cuts` is a buffer. `O(pieces that meet its box x
/// sides)`.
pub(super) fn cut_under(pieces: &mut Vec<(EdgePiece, u32)>, cover: &Cover<'_>, cuts: &mut Vec<f64>) {
    let n = cover.ring.len();
    for k in 0..pieces.len() {
        let (piece, owner) = pieces[k];
        if owner == cover.surface || !may_lie_under(&piece, cover.class, cover.bounds) {
            continue;
        }
        let same = cover.class == piece.code & !BARE_BIT;
        let length = chord(&piece);
        let d = sub(piece.b, piece.a).map(|v| v / length);
        let along_and_off = |[x, z]: [f64; 2]| {
            let (x, z) = (x - piece.a[0], z - piece.a[1]);
            (x * d[0] + z * d[1], d[0] * z - d[1] * x)
        };
        // A surface beside the piece's line, or before or after its ends: most neighbours. An
        // outward arc lies within its circle.
        let [mut along, mut off] = [[f64::INFINITY, f64::NEG_INFINITY]; 2];
        let corners = cover.ring.iter().map(|&p| (p, 0.0));
        for (p, r) in corners.chain(cover.arcs.iter().map(|arc| (arc.centre, arc.radius.max(0.0)))) {
            let (s, h) = along_and_off(p);
            along = [along[0].min(s - r), along[1].max(s + r)];
            off = [off[0].min(h - r), off[1].max(h + r)];
        }
        if off[0] > -JOINT_M || off[1] < JOINT_M || along[0] > length || along[1] < 0.0 {
            continue;
        }
        // Where its line crosses the ring, metres along it.
        cuts.clear();
        cuts.push(0.0);
        let mut cut = |s: f64| {
            if s > LEAST_PIECE_M && s < length - LEAST_PIECE_M {
                cuts.push(s);
            }
        };
        for i in 0..n {
            let [(sp, hp), (sq, hq)] = [i, (i + 1) % n].map(|i| along_and_off(cover.ring[i]));
            if (hp > 0.0) != (hq > 0.0) {
                cut(sp + (sq - sp) * (hp / (hp - hq)));
            }
        }
        for arc in cover.arcs {
            let (along, off) = along_and_off(arc.centre);
            let half = (arc.radius * arc.radius - off * off).max(0.0).sqrt();
            cut(along - half);
            cut(along + half);
        }
        cuts.sort_unstable_by(f64::total_cmp);
        cuts.push(length);
        let at = |s: f64| [0, 1].map(|axis| piece.a[axis] + d[axis] * s);
        let under = |from: f64, to: f64| {
            let [x, z] = at(0.5 * (from + to));
            [JOINT_M, -JOINT_M].into_iter().all(|off| {
                ring_holds(cover.ring, cover.arcs, x - d[1] * off, z + d[0] * off)
            })
        };
        if !cuts.windows(2).any(|w| under(w[0], w[1])) {
            continue;
        }
        // What is left, in runs of one kind: the first takes the piece's place.
        let soft = |s: f64| piece.soft[0] + (piece.soft[1] - piece.soft[0]) * (s / length);
        let mut left = 0;
        let mut start = 0.0;
        for i in 1..cuts.len() {
            let (s, last) = (cuts[i], i + 1 == cuts.len());
            let hidden = under(cuts[i - 1], s);
            if !last && under(s, cuts[i + 1]) == hidden {
                continue;
            }
            let from = std::mem::replace(&mut start, s);
            if hidden && same {
                continue;
            }
            let run = EdgePiece {
                a: if from == 0.0 { piece.a } else { at(from) },
                b: if last { piece.b } else { at(s) },
                soft: [soft(from), if last { piece.soft[1] } else { soft(s) }],
                ..piece
            };
            let run = match hidden {
                true => EdgePiece { soft: [0.0; 2], code: with_paving_beyond(piece.code), ..run },
                false => run,
            };
            if left == 0 {
                pieces[k].0 = run;
            } else {
                pieces.push((run, owner));
            }
            left += 1;
        }
        if left == 0 {
            // No length: left out with the joints.
            pieces[k].0 = EdgePiece { b: piece.a, ..piece };
        }
    }
    pieces.retain(|(piece, _)| piece.a != piece.b);
}

/// Pushes the pieces of one site without its joints: the stretches of a straight piece another
/// straight one lies on, their paving on opposite sides. Between two pavings of one class the
/// ground is the same on both, so such a line draws nothing, but it would be the nearest piece to
/// ground beside an arc and hide it (a corner two surfaces make is filled by a third). Between two
/// classes both sides stay, neither of them bare: a bare stretch may run a little past the corner
/// where the next surface begins. What is left of a side keeps its own ends' bits. Each is pushed
/// with its surface. O(pieces^2).
pub(super) fn push_without_joints(
    pieces: &[(EdgePiece, u32)],
    mut push: impl FnMut(EdgePiece, u32),
) {
    let class = |piece: &EdgePiece| piece.code & !BARE_BIT;
    let straight = |piece: &&EdgePiece| piece.radius == 0.0;
    for (piece, owner) in pieces {
        let mut push = |part: EdgePiece| push(part, *owner);
        if !straight(&piece) {
            push(*piece);
            continue;
        }
        let length = chord(piece);
        let d = sub(piece.b, piece.a).map(|v| v / length);
        // The stretch of `piece` another one lies on, metres along it, and whether that is of its
        // class. Two hard sides of two classes stay whole.
        let [ax, az] = piece.a;
        let off = |p: [f64; 2]| (d[0] * (p[1] - az) - d[1] * (p[0] - ax)).abs() > JOINT_M;
        let along = |p: [f64; 2]| (p[0] - ax) * d[0] + (p[1] - az) * d[1];
        let covered = |other: &EdgePiece| {
            // Most lie off its line: asked first, of every pair of a site's pieces.
            if off(other.b) || off(other.a) {
                return None;
            }
            let same = class(other) == class(piece);
            let (from, to) = (along(other.b), along(other.a));
            ((same || piece.is_bare()) && from < to).then_some((from, to, same))
        };
        let soft = |s: f64| piece.soft[0] + (piece.soft[1] - piece.soft[0]) * (s / length);
        let mut done = 0.0;
        while length - done > LEAST_PIECE_M {
            let stretches =
                pieces.iter().map(|(other, _)| other).filter(straight).filter_map(covered);
            let next = stretches
                .filter(|(from, to, _)| {
                    *to > done + LEAST_PIECE_M && *from < length - LEAST_PIECE_M
                })
                .min_by(|p, q| p.0.total_cmp(&q.0));
            let (from, to, same) = next.unwrap_or((length, length, true));
            let part = |from: f64, to: f64| {
                let at = |s: f64| [0, 1].map(|axis| piece.a[axis] + d[axis] * s);
                let (first, last) = (from <= 0.0, to >= length);
                EdgePiece {
                    a: if first { piece.a } else { at(from) },
                    b: if last { piece.b } else { at(to) },
                    soft: [
                        if first { piece.soft[0] } else { soft(from) },
                        if last { piece.soft[1] } else { soft(to) },
                    ],
                    ..*piece
                }
            };
            if from - done > LEAST_PIECE_M {
                push(part(done, from));
            }
            if !same {
                let from = if from - done > LEAST_PIECE_M { from } else { done };
                push(EdgePiece { soft: [0.0; 2], code: with_paving_beyond(piece.code), ..part(from, to) });
            }
            done = to;
        }
    }
}

/// A stretch of a drawn paving's edge with bare ground beyond it, the paving on its left.
#[derive(Clone, Copy, Debug)]
pub(crate) struct BareSide {
    /// The authored surface whose ring it is of.
    pub(crate) surface: usize,
    /// Its two ends, world `[x, z]`.
    pub(crate) a: [f64; 2],
    /// Its end.
    pub(crate) b: [f64; 2],
    /// The signed radius of the arc it is, as [`OutlineRing::radii`] has it; 0 for a straight one.
    pub(crate) radius: f64,
}

/// The bare stretches of a site's drawn `rings` as the bake draws them, each surface of the material
/// `material` gives: without its joints and what lies under another surface ([`cut_under`],
/// [`push_without_joints`]). What a raised kerb stands on (`edging.rs`). O(sides x rings + pieces^2).
pub(crate) fn bare_sides(
    rings: &[OutlineRing],
    material: impl Fn(usize) -> SiteSurfaceMaterial,
) -> Vec<BareSide> {
    let mut pieces = Vec::new();
    let mut corners: Vec<Vec<[f64; 2]>> = Vec::with_capacity(rings.len());
    for (number, ring) in rings.iter().enumerate() {
        let class = material_class(material(ring.surface));
        let points: Vec<_> = ring.points.iter().map(|p| [p.x, p.y].map(f64::from)).collect();
        for (i, &a) in points.iter().enumerate() {
            let b = points[(i + 1) % points.len()];
            let side = (a, b, f64::from(ring.radii[i]));
            let runs = ring.runs(i).iter().copied();
            push_side_pieces(side, class, runs, |piece| pieces.push((piece, number as u32)));
        }
        corners.push(points);
    }
    let mut cuts = Vec::new();
    for (number, (ring, points)) in rings.iter().zip(&corners).enumerate() {
        let n = points.len();
        let arcs: Vec<Arc> = (0..n)
            .filter_map(|i| Arc::new(points[i], points[(i + 1) % n], f64::from(ring.radii[i])))
            .collect();
        let mut bounds = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
        for [x0, z0, x1, z1] in
            points.iter().map(|&[x, z]| [x, z, x, z]).chain(arcs.iter().map(Arc::bounds))
        {
            let [a, b, c, d] = bounds;
            bounds = [a.min(x0), b.min(z0), c.max(x1), d.max(z1)];
        }
        let class = material_class(material(ring.surface));
        let cover = Cover { surface: number as u32, class, ring: points, arcs: &arcs, bounds };
        cut_under(&mut pieces, &cover, &mut cuts);
    }
    let mut sides = Vec::new();
    push_without_joints(&pieces, |piece, number| {
        if piece.is_bare() {
            let surface = rings[number as usize].surface;
            sides.push(BareSide { surface, a: piece.a, b: piece.b, radius: piece.radius });
        }
    });
    sides
}

// The code of a piece with paving beyond it.
fn with_paving_beyond(code: u8) -> u8 {
    code & !BARE_BIT
}

/// One curved side of a ring, for [`ring_holds`] and the raster.
#[derive(Clone, Copy, Debug)]
pub(super) struct Arc {
    a: [f64; 2],
    b: [f64; 2],
    centre: [f64; 2],
    radius: f64,
}

impl Arc {
    /// The side from `a` to `b` of signed radius `radius`, `None` for a straight one.
    pub(super) fn new(a: [f64; 2], b: [f64; 2], radius: f64) -> Option<Self> {
        arc_centre(a, b, radius).map(|centre| Self { a, b, centre, radius })
    }

    /// The box of the ground between it and its chord.
    pub(super) fn bounds(&self) -> [f64; 4] {
        let ([ax, az], [bx, bz]) = (self.a, self.b);
        let ends = [ax.min(bx), az.min(bz), ax.max(bx), az.max(bz)];
        arc_bounds(ends, self.a, self.b, self.centre, self.radius)
    }

    // Whether the ground between the arc and its chord holds the point. Closed at the arc of an
    // outward side; the chord itself belongs to it.
    fn segment_holds(&self, x: f64, z: f64) -> bool {
        let side = cross(self.a, self.b, [x, z]) * self.radius.signum();
        let v = [x - self.centre[0], z - self.centre[1]];
        let past = v[0] * v[0] + v[1] * v[1] - self.radius * self.radius;
        side <= 0.0 && (past < 0.0 || (past == 0.0 && self.radius > 0.0))
    }
}

/// Whether the ring with the corners `ring` and the curved sides `arcs` holds the point: its
/// polygon with the ground between each outward arc and its chord added and between each inward
/// one and its chord taken away. O(corners).
pub(super) fn ring_holds(ring: &[[f64; 2]], arcs: &[Arc], x: f64, z: f64) -> bool {
    let mut holds = polygon_holds(ring, x, z);
    for arc in arcs.iter().filter(|arc| arc.segment_holds(x, z)) {
        holds = arc.radius > 0.0;
    }
    holds
}

fn sub(p: [f64; 2], q: [f64; 2]) -> [f64; 2] {
    [p[0] - q[0], p[1] - q[1]]
}

fn cross(a: [f64; 2], b: [f64; 2], p: [f64; 2]) -> f64 {
    let (d, w) = (sub(b, a), sub(p, a));
    d[0] * w[1] - d[1] * w[0]
}

fn chord(piece: &EdgePiece) -> f64 {
    let d = sub(piece.b, piece.a);
    d[0].hypot(d[1])
}

// The centre of the shorter arc of signed radius `radius` from `a` to `b`: from the chord's
// middle to its left for a positive one.
fn arc_centre(a: [f64; 2], b: [f64; 2], radius: f64) -> Option<[f64; 2]> {
    let d = sub(b, a);
    let length = d[0].hypot(d[1]);
    if radius == 0.0 || length == 0.0 {
        return None;
    }
    let half = 0.5 * length;
    let rise = (radius * radius - half * half).max(0.0).sqrt() * radius.signum() / length;
    Some([0.5 * (a[0] + b[0]) - d[1] * rise, 0.5 * (a[1] + b[1]) + d[0] * rise])
}

// `ends`, the box of an arc's ends, grown by the circle's outermost points inside its sector.
fn arc_bounds(ends: [f64; 4], a: [f64; 2], b: [f64; 2], c: [f64; 2], radius: f64) -> [f64; 4] {
    let (sign, r) = (radius.signum(), radius.abs());
    let (ca, cb) = (sub(a, c), sub(b, c));
    let mut bounds = ends;
    for v in [[r, 0.0], [0.0, r], [-r, 0.0], [0.0, -r]] {
        if sign * (ca[0] * v[1] - ca[1] * v[0]) >= 0.0 && sign * (v[0] * cb[1] - v[1] * cb[0]) >= 0.0
        {
            let p = [c[0] + v[0], c[1] + v[1]];
            bounds = [
                bounds[0].min(p[0]),
                bounds[1].min(p[1]),
                bounds[2].max(p[0]),
                bounds[3].max(p[1]),
            ];
        }
    }
    bounds
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::terrain::graded::mask_fixtures::piece_at;

    // A quarter, a slight and a wide arc, outward and inward, in a tile's far corner.
    fn arcs() -> Vec<EdgePiece> {
        let mut out = Vec::new();
        for radius in [0.6_f64, -1.0, 0.15] {
            for degrees in [20.0_f64, 90.0, 150.0] {
                let (from, turn) = (0.7_f64, degrees.to_radians() * radius.signum());
                let at = |angle: f64| {
                    let r = radius.abs();
                    [61.3 + r * angle.cos(), 62.9 + r * angle.sin()]
                };
                let (a, b) = (at(from), at(from + turn));
                out.push(EdgePiece { a, b, radius, soft: [0.1, 0.2], code: BARE_BIT + 1 });
            }
        }
        out
    }

    // The ends on the arc of `n` chords.
    fn on_arc(piece: &EdgePiece, n: usize) -> Vec<[f64; 2]> {
        let c = piece.centre().expect("an arc");
        let angle = |p: [f64; 2]| (p[1] - c[1]).atan2(p[0] - c[0]);
        let mut turn = angle(piece.b) - angle(piece.a);
        if turn * piece.radius < 0.0 {
            turn += piece.radius.signum() * std::f64::consts::TAU;
        }
        let r = piece.radius.abs();
        (0..=n)
            .map(|k| {
                let at = angle(piece.a) + turn * k as f64 / n as f64;
                [c[0] + r * at.cos(), c[1] + r * at.sin()]
            })
            .collect()
    }

    #[test]
    fn an_arcs_distance_side_and_box_are_the_circles_in_rust_and_in_the_shader() {
        for piece in arcs() {
            let points = on_arc(&piece, 4000);
            let bounds = piece.bounds();
            for p in &points {
                assert!(p[0] >= bounds[0] - 1e-9 && p[0] <= bounds[2] + 1e-9);
                assert!(p[1] >= bounds[1] - 1e-9 && p[1] <= bounds[3] + 1e-9);
            }
            let row = piece.row([0.0, 0.0]);
            for i in 0..80 {
                for j in 0..80 {
                    let p = [59.3 + i as f64 * 0.05 + 0.007, 60.9 + j as f64 * 0.05 + 0.003];
                    let (at, inside) = piece.at(p[0], p[1]);
                    let brute = points.iter().map(|q| (p[0] - q[0]).hypot(p[1] - q[1]));
                    let brute = brute.fold(f64::INFINITY, f64::min);
                    assert!((at.distance - brute).abs() < 1e-3, "{piece:?} at {p:?}");
                    let hit = piece_at(row, [p[0] as f32, p[1] as f32], 0);
                    let signed = if inside { -at.distance } else { at.distance };
                    assert!((f64::from(hit.signed_distance) - signed).abs() < 1e-4, "{piece:?} {p:?}");
                }
            }
        }
    }

    // A rectangle with an outward and an inward arc holds what the polygon of its fine chords does.
    #[test]
    fn a_ring_with_arcs_holds_the_ground_its_fine_polygon_holds() {
        let ring = [[0.0, 0.0], [3.0, 0.0], [4.0, 1.0], [4.0, 4.0], [1.0, 4.0], [0.0, 3.0]];
        let radii = [0.0, 1.0, 0.0, 0.0, -1.0, 0.0];
        let (mut arcs, mut fine) = (Vec::new(), Vec::new());
        for i in 0..ring.len() {
            let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
            arcs.extend(Arc::new(a, b, radii[i]));
            let piece = EdgePiece { a, b, radius: radii[i], soft: [0.0; 2], code: 1 };
            if radii[i] == 0.0 {
                fine.push(a);
            } else {
                let points = on_arc(&piece, 2000);
                fine.extend_from_slice(&points[..2000]);
            }
        }
        assert_eq!(arcs.len(), 2);
        for i in 0..100 {
            for j in 0..100 {
                let (x, z) = (-0.5 + i as f64 * 0.0503, -0.5 + j as f64 * 0.0503);
                assert_eq!(ring_holds(&ring, &arcs, x, z), polygon_holds(&fine, x, z), "({x}, {z})");
            }
        }
    }

    #[test]
    fn a_side_is_cut_where_bare_ground_begins_and_ends() {
        let cut = |radius: f64, runs: &[[f64; 4]]| {
            let mut out = Vec::new();
            let side = ([2.0, 1.0], [2.0, 5.0], radius);
            push_side_pieces(side, 2, runs.iter().copied(), |piece| out.push(piece));
            out
        };
        let whole = cut(0.0, &[]);
        assert_eq!(whole.len(), 1);
        assert_eq!((whole[0].code, whole[0].soft), (2, [0.0; 2]));
        let three = cut(0.0, &[[1.0, 1.5, 0.0, 0.2], [1.5, 3.0, 0.2, 0.2]]);
        let z: Vec<_> = three.iter().map(|p| (p.a[1], p.b[1], p.code, p.soft)).collect();
        let bare = BARE_BIT + 2;
        assert_eq!(z, [
            (1.0, 2.0, 2, [0.0; 2]),
            (2.0, 2.5, bare, [0.0, 0.2]),
            (2.5, 4.0, bare, [0.2, 0.2]),
            (4.0, 5.0, 2, [0.0; 2]),
        ]);
        let all = cut(0.0, &[[0.0, 4.0, 0.2, 0.2]]);
        assert_eq!((all.len(), all[0].b, all[0].code), (1, [2.0, 5.0], bare));
        let arc = cut(2.5, &[[0.0, 4.6, 0.1, 0.2]]);
        assert_eq!((arc.len(), arc[0].radius, arc[0].soft), (1, 2.5, [0.1, 0.2]));
    }

    #[test]
    fn a_joint_of_one_paving_leaves_no_piece() {
        let hard = |a, b, code| EdgePiece { a, b, radius: 0.0, soft: [0.0; 2], code };
        let long = hard([0.0, 0.0], [10.0, 0.0], 2);
        let kept = |others: &[EdgePiece]| {
            let mut out = Vec::new();
            let pieces = (0..).zip(std::iter::once(long).chain(others.iter().copied()));
            let pieces: Vec<_> = pieces.map(|(k, piece)| (piece, k)).collect();
            push_without_joints(&pieces, |piece, _| out.push(piece));
            out
        };
        // the middle of the side is a joint, and the other side of it goes too
        let left = kept(&[hard([7.0, 1.0e-4], [4.0, 0.0], 2)]);
        assert_eq!(left, [hard([0.0, 0.0], [4.0, 0.0], 2), hard([7.0, 0.0], [10.0, 0.0], 2)]);
        // all of it, by two that touch
        assert!(kept(&[hard([10.0, 0.0], [4.0, 0.0], 2), hard([4.0, 0.0], [0.0, 0.0], 2)]).is_empty());
        // another class, the same direction and another line leave it whole
        for other in [
            hard([7.0, 0.0], [4.0, 0.0], 1),
            hard([4.0, 0.0], [7.0, 0.0], 2),
            hard([7.0, 0.1], [4.0, 0.1], 2),
        ] {
            assert_eq!(kept(&[other]), [long, other]);
        }
        // a bare stretch that runs on under another class's side is hard there
        let bare = |a, b| EdgePiece { soft: [0.2; 2], ..hard(a, b, 1 + BARE_BIT) };
        assert_eq!(kept(&[bare([14.0, 0.0], [9.0, 0.0])]), [
            long,
            bare([14.0, 0.0], [10.0, 0.0]),
            hard([10.0, 0.0], [9.0, 0.0], 1),
        ]);
    }

    // A side's stretch under another surface goes, a side on the other's own edge stays, and so
    // does all of a surface that lies over another class.
    #[test]
    fn a_side_under_another_surface_leaves_no_piece() {
        let hard = |a, b, code| EdgePiece { a, b, radius: 0.0, soft: [0.0; 2], code };
        let ring = [[2.0, -1.0], [6.0, -1.0], [6.0, 1.0], [2.0, 1.0]];
        let cut = |piece: EdgePiece, class: u8, surface: u32| {
            let mut pieces = vec![(piece, 1)];
            let bounds = [2.0, -1.0, 6.0, 1.0];
            let cover = Cover { surface, class, ring: &ring, arcs: &[], bounds };
            cut_under(&mut pieces, &cover, &mut Vec::new());
            pieces.into_iter().map(|(piece, _)| piece).collect::<Vec<_>>()
        };
        let across = hard([0.0, 0.0], [10.0, 0.0], 1);
        let left = [hard([0.0, 0.0], [2.0, 0.0], 1), hard([6.0, 0.0], [10.0, 0.0], 1)];
        assert_eq!(cut(across, 1, 2), left);
        assert_eq!(cut(across, 2, 2), [across]);
        assert_eq!(cut(hard([3.0, 0.0], [5.0, 0.0], 1), 1, 2), []);
        let on_its_edge = hard([3.0, 1.0], [5.0, 1.0], 1);
        assert_eq!(cut(on_its_edge, 1, 2), [on_its_edge]);
        let soft = EdgePiece { soft: [0.0, 0.2], code: 1 + BARE_BIT, ..across };
        assert_eq!(cut(soft, 1, 2)[1].soft, [0.12, 0.2]);
        let codes: Vec<_> = cut(soft, 2, 2).iter().map(|p| (p.a[0], p.b[0], p.code)).collect();
        assert_eq!(codes, [(0.0, 2.0, 9), (2.0, 6.0, 1), (6.0, 10.0, 9)]);
    }
}
