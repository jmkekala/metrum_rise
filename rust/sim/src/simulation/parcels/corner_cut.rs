// SPDX-License-Identifier: GPL-3.0-or-later

//! The cut at an outer street corner (`PARCEL-80`, round P80-L2): the chord kernel of
//! `docs/parcels.md` section 3.9 ("An outer street corner") and 8.3, called by the cut of a
//! block (`frontage/cut.rs`) and by the strips' preparation (`strips/prep.rs`).
//!
//! The block maker marks an outer street corner by the first and last outline vertex of its
//! rounding. This module is given those marks as plain vertex indices and answers three
//! questions, integers deciding each:
//!
//! - [`live_marks`]: which marks are live in a block (rule 2), marks nearer than `W` of
//!   frontage made one, with the corner point and the bisector (rule 3);
//! - [`chord`]: where the ray from the corner point along the bisector first meets the
//!   outline, the hit rounded inward to the lattice, or why no chord is made there;
//! - [`corner_parts`]: the block cut at each live mark in outline order by its chord, each
//!   part a block of its own (rule 5), or the block whole where a chord is not made.
//!
//! A chord split parts a simple polygon in two along one segment between two points of its
//! outline: both parts hold the chord's two points, so they cannot overlap, and their areas sum
//! to the land's (with the hit, when it is a new point, put into its edge).

use super::box_split::shape::{ShapeScratch, oriented_box};
use super::geom::{
    cross, is_simple, len2, polygons_overlap, round_inward, round_len, sub, twice_area,
};
use super::hash::mix;
use super::rect::{RectScratch, rect_fit};
use super::types::{
    Block, BlockError, BlockInput, BuiltParcel, EdgeKind, NO_SIDE, Point, Profile, StreetSide,
};

/// A live mark of a block: an outer street corner the kernel cuts at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiveMark {
    /// The street side the rounding belongs to, as an index into [`Block::sides`].
    pub side: u32,
    /// First outline vertex of the rounding (of marks made one, of the first one's rounding).
    pub first: u32,
    /// Last outline vertex of the rounding (of marks made one, of the last one's rounding).
    pub last: u32,
    /// The corner point `P`: the rounding's vertex nearest to half its length, the earlier on
    /// a tie.
    pub at: u32,
    /// The bisector's direction into the land: the left normal of the chord from the
    /// rounding's first vertex to its last. Not of unit length.
    pub bisector: Point,
}

/// The chord at a live mark: from the corner point to the first point of the outline that the
/// ray along the bisector meets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chord {
    /// The corner point's vertex.
    pub at: u32,
    /// The outline edge the ray first meets.
    pub edge: u32,
    /// The chord's far end: the hit rounded inward against `edge` (a lattice point in the land,
    /// at most one rounding in), or a vertex of `edge`.
    pub end: Point,
    /// The vertex the far end is, when it is one.
    pub end_vertex: Option<u32>,
}

/// Why no chord is made at a live mark; the land then stays whole there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChordRefusal {
    /// The ray meets no edge (a degenerate rounding: its first and last vertex are one point).
    NoHit,
    /// The chord would end on an edge of this kind (a street edge or a curb return), or at a
    /// vertex of one.
    EndsOn(EdgeKind),
    /// A part is no simple polygon of positive area.
    NotSimple,
    /// A part has less than `W` of street frontage (test 1 of section 8.5).
    Frontage,
    /// A part has less than `W x D` of area (test 2).
    Area,
    /// A part has no rectangle of its own, or the building rectangle does not fit at its
    /// street frontage (test 3).
    Rectangle,
    /// A built parcel shares area with both parts.
    BuiltOnChord,
    /// A built parcel shares area with neither part.
    BuiltInNoPart,
    /// A part is refused by [`Block::new`].
    Block(BlockError),
}

/// One part of a block cut at its corners.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CornerPart {
    /// The part as a block of its own, in normal form, with the built parcels it holds.
    pub block: Block,
    /// The part's outline edges that are chords: land edges with no frontage.
    pub chord_edges: Vec<u32>,
}

/// What [`corner_parts`] made of a block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CornerParts {
    /// The parts in the order they were made: a part cut again is replaced by its two parts.
    /// The block whole, byte for byte, when no chord is made.
    pub parts: Vec<CornerPart>,
    /// The corner point of each live mark at which no chord was made, with the reason.
    pub refused: Vec<(Point, ChordRefusal)>,
}

// Street frontage of edge `e` of `pts`: its rounded length.
fn edge_len(pts: &[Point], e: usize) -> i64 {
    let n = pts.len();
    round_len(len2(sub(pts[(e + 1) % n], pts[e])))
}

/// The live marks of `block` (rule 2), in outline order (by corner point vertex), for marks
/// given as the first and last outline vertex of each rounding and the profile's width `w`.
///
/// A mark counts only when every edge of its rounding is a street edge of one side. Marks of
/// one side whose roundings lie nearer than `w` of frontage are first made one: its rounding
/// runs from the first's first vertex to the last's last. A mark is then live when the edge
/// before its rounding and the edge after it are street edges of its side and the side has at
/// least `w` of frontage before the rounding and after it (to the side's end in this block).
/// Measuring past the next mark changes nothing: marks not made one lie `w` apart.
///
/// `O(n + m log m)` for `n` vertices and `m` marks: each side's gaps and each mark's walks are
/// bounded by the outline, the walks stop at `w`.
pub fn live_marks(block: &Block, marks: &[(u32, u32)], w: i64) -> Vec<LiveMark> {
    let pts = block.outline();
    let n = pts.len();
    let (kinds, sides) = (block.edge_kinds(), block.edge_sides());
    let street_of = |e: usize, s: u32| kinds[e] == EdgeKind::Street && sides[e] == s;

    // Each counted mark as (side, offset of its first vertex from the side's origin, first
    // vertex, edges of the rounding). A side that is not closed has its first edge as origin;
    // a closed side the least first vertex of its marks, so no rounding passes the origin.
    let mut counted: Vec<(u32, usize, usize, usize)> = Vec::with_capacity(marks.len());
    for &(f, l) in marks {
        let (f, l) = (f as usize, l as usize);
        if f >= n || l >= n || f == l {
            continue;
        }
        let span = (l + n - f) % n;
        let s = sides[f];
        if s == NO_SIDE || !(0..span).all(|i| street_of((f + i) % n, s)) {
            continue;
        }
        counted.push((s, 0, f, span));
    }
    for s in 0..block.sides().len() as u32 {
        let side = block.sides()[s as usize];
        let origin = if side.closed {
            let least = counted.iter().filter(|c| c.0 == s).map(|c| c.2).min();
            least.unwrap_or(0)
        } else {
            side.first_edge as usize
        };
        for c in counted.iter_mut().filter(|c| c.0 == s) {
            c.1 = (c.2 + n - origin) % n;
        }
    }
    counted.sort_unstable();
    counted.dedup();

    // Marks made one, per side in order: (side, offset, first vertex, edges of the whole
    // rounding). Offsets grow along the side, so a group's end is its offset plus its edges.
    let gap_of = |from: usize, edges: usize| -> i64 {
        (0..edges).map(|k| edge_len(pts, (from + k) % n)).sum()
    };
    let mut groups: Vec<(u32, usize, usize, usize)> = Vec::with_capacity(counted.len());
    let mut i = 0;
    while i < counted.len() {
        let s = counted[i].0;
        let start = groups.len();
        while let Some(&(_, off, f, span)) = counted.get(i).filter(|c| c.0 == s) {
            i += 1;
            if let Some(g) = groups[start..].last_mut() {
                let end = g.1 + g.3;
                // a rounding that starts inside the group's (none should) joins it
                let gap_edges = off.saturating_sub(end);
                if gap_edges == 0 || gap_of(g.2 + g.3, gap_edges) < w {
                    g.3 = (off + span).max(end) - g.1;
                    continue;
                }
            }
            groups.push((s, off, f, span));
        }
        // a closed side's last group may join its first round the origin
        if block.sides()[s as usize].closed && groups.len() - start >= 2 {
            let (first, last) = (groups[start], groups[groups.len() - 1]);
            let gap_edges = (n + first.1).saturating_sub(last.1 + last.3);
            if gap_edges == 0 || gap_of(last.2 + last.3, gap_edges) < w {
                groups.pop();
                groups[start] = (s, last.1, last.2, last.3 + gap_edges + first.3);
            }
        }
    }

    let mut out = Vec::with_capacity(groups.len());
    for (s, _, f, span) in groups {
        if span >= n {
            continue;
        }
        let l = (f + span) % n;
        let (before, after) = ((f + n - 1) % n, l);
        if !street_of(before, s) || !street_of(after, s) {
            continue;
        }
        let reach = |step_back: bool| {
            let mut sum = 0i64;
            let mut e = if step_back { before } else { after };
            for _ in 0..n - span {
                if !street_of(e, s) || sum >= w {
                    break;
                }
                sum += edge_len(pts, e);
                e = if step_back {
                    (e + n - 1) % n
                } else {
                    (e + 1) % n
                };
            }
            sum
        };
        if reach(true) < w || reach(false) < w {
            continue;
        }
        // the corner point: the vertex nearest to half the rounding's length, the earlier on a tie
        let whole: i64 = (0..span).map(|k| edge_len(pts, (f + k) % n)).sum();
        let (mut along, mut best) = (0i64, (i64::MAX, f));
        for k in 0..=span {
            let off = (2 * along - whole).abs();
            if off < best.0 {
                best = (off, (f + k) % n);
            }
            if k < span {
                along += edge_len(pts, (f + k) % n);
            }
        }
        let d = sub(pts[l], pts[f]);
        out.push(LiveMark {
            side: s,
            first: f as u32,
            last: l as u32,
            at: best.1 as u32,
            bisector: [-d[1], d[0]],
        });
    }
    out.sort_unstable_by_key(|m| m.at);
    out
}

/// The chord of `mark` in `block` (rule 5): the ray from the corner point along the bisector
/// against every outline edge but the two at the corner point; the least positive parameter
/// with the foot on the edge wins, compared as fractions (`O(n)`, products under `2^100` for
/// blocks within 2 km). A hit inside an edge is rounded inward against that edge
/// ([`round_inward`]). No chord is made when the far end lies on a street edge or a curb
/// return, or at a vertex of one.
pub fn chord(block: &Block, mark: &LiveMark) -> Result<Chord, ChordRefusal> {
    let pts = block.outline();
    let n = pts.len();
    let p = mark.at as usize;
    let u = mark.bisector;
    if u == [0, 0] {
        return Err(ChordRefusal::NoHit);
    }
    // (t numerator, denominator, edge, foot numerator): t = tn / den along `u`, the foot at
    // sn / den along the edge
    let mut best: Option<(i128, i128, usize, i128)> = None;
    for k in 0..n {
        if k == p || (k + 1) % n == p {
            continue;
        }
        let (e0, e1) = (pts[k], pts[(k + 1) % n]);
        let e = sub(e1, e0);
        let mut den = cross(u, e);
        if den == 0 {
            continue;
        }
        let w = sub(e0, pts[p]);
        let (mut tn, mut sn) = (cross(w, e), cross(w, u));
        if den < 0 {
            (den, tn, sn) = (-den, -tn, -sn);
        }
        if tn <= 0 || sn < 0 || sn >= den {
            continue;
        }
        if best.is_none_or(|b| tn * b.1 < b.0 * den) {
            best = Some((tn, den, k, sn));
        }
    }
    let (_, den, k, sn) = best.ok_or(ChordRefusal::NoHit)?;
    let (e0, e1) = (pts[k], pts[(k + 1) % n]);
    let end = if sn == 0 {
        e0
    } else {
        let e = sub(e1, e0);
        let num = [
            e0[0] as i128 * den + e[0] as i128 * sn,
            e0[1] as i128 * den + e[1] as i128 * sn,
        ];
        round_inward(num, den, e0, e1)
    };
    let end_vertex = if end == e0 {
        Some(k)
    } else if end == e1 {
        Some((k + 1) % n)
    } else {
        None
    };
    let kinds = block.edge_kinds();
    let touched = match end_vertex {
        Some(v) => [kinds[(v + n - 1) % n], kinds[v]],
        None => [kinds[k], kinds[k]],
    };
    if let Some(&kind) = touched.iter().find(|&&kind| kind != EdgeKind::Land) {
        return Err(ChordRefusal::EndsOn(kind));
    }
    Ok(Chord {
        at: p as u32,
        edge: k as u32,
        end,
        end_vertex: end_vertex.map(|v| v as u32),
    })
}

// A block as the block maker writes it, with a chord flag per edge: the outline's vertices
// from `from` round to `to` (cyclic) of `part`, `lead` (a new point, then the rest of edge
// `k`) before them, `tail` (a new point) after them; the edge that closes the ring is a new
// chord when `close` is set, else the outline's own edge `to`. Sides that keep a street edge
// are renumbered in order of first use. `O(n)` with `O(s)` per street edge for `s` sides.
fn written(
    part: &Part,
    from: usize,
    to: usize,
    lead: Option<(Point, usize)>,
    tail: Option<Point>,
    close: bool,
    key: u64,
) -> (BlockInput, Vec<bool>) {
    let block = &part.block;
    let (pts, kinds, sides) = (block.outline(), block.edge_kinds(), block.edge_sides());
    let n = pts.len();
    let count = (to + n - from) % n + 1;
    let size = count + usize::from(lead.is_some()) + usize::from(tail.is_some());
    let mut outline = Vec::with_capacity(size);
    let mut edge_kind = Vec::with_capacity(size);
    let mut edge_side = Vec::with_capacity(size);
    let mut chord = Vec::with_capacity(size);
    let mut push = |q: Point, e: Option<usize>| {
        outline.push(q);
        match e {
            Some(e) => {
                edge_kind.push(kinds[e]);
                edge_side.push(sides[e]);
                chord.push(part.chord[e]);
            }
            None => {
                edge_kind.push(EdgeKind::Land);
                edge_side.push(NO_SIDE);
                chord.push(true);
            }
        }
    };
    if let Some((q, k)) = lead {
        push(q, Some(k));
    }
    for i in 0..count {
        let v = (from + i) % n;
        // the last vertex's edge: to the tail (the start of the hit edge), or the closing edge
        let own = i + 1 < count || tail.is_some() || !close;
        push(pts[v], own.then_some(v));
    }
    if let Some(q) = tail {
        push(q, None);
    }
    let mut map: Vec<u32> = Vec::new();
    let mut part_sides = Vec::new();
    for i in 0..outline.len() {
        if edge_kind[i] != EdgeKind::Street || edge_side[i] == NO_SIDE {
            edge_side[i] = NO_SIDE;
            continue;
        }
        let old = edge_side[i];
        let at = map.iter().position(|&s| s == old).unwrap_or_else(|| {
            let s = block.sides()[old as usize];
            map.push(old);
            part_sides.push(StreetSide {
                start_key: s.start_key,
                end_key: s.end_key,
                dead_end: s.dead_end,
                rim: s.rim,
            });
            map.len() - 1
        });
        edge_side[i] = at as u32;
    }
    let input = BlockInput {
        key,
        outline,
        edge_kind,
        edge_side,
        sides: part_sides,
        built: Vec::new(),
        // a part is cut no further at a corner: its marks were this cut's
        corners: Vec::new(),
    };
    (input, chord)
}

// A part while the cut goes on: the block and, per outline edge, whether it is a chord.
struct Part {
    block: Block,
    chord: Vec<bool>,
}

// The written part put into normal form, its chord flags turned with its outline (a part of
// positive area is counter-clockwise already, so normal form only turns it to start at its
// smallest vertex). `O(n)`.
fn normal(input: BlockInput, chord: Vec<bool>) -> Result<Part, ChordRefusal> {
    let block = Block::new(&input).map_err(ChordRefusal::Block)?;
    let n = chord.len();
    let start = vertex_of(&input.outline, block.outline()[0]).unwrap_or(0);
    let chord = (0..n).map(|j| chord[(j + start) % n]).collect();
    Ok(Part { block, chord })
}

// Tests 1 to 3 of section 8.5 on a part, as the box split tests a root: `W` of street
// frontage, `W x D` of area, a rectangle of its own and the building rectangle at its street
// frontage. `O(n log n)` for the rectangle and the hull.
fn root_tests(
    input: &BlockInput,
    profile: &Profile,
    rect: &mut RectScratch,
    shape: &mut ShapeScratch,
) -> Result<(), ChordRefusal> {
    let pts = &input.outline;
    let front: Vec<bool> = (input.edge_kind.iter())
        .map(|&k| k == EdgeKind::Street)
        .collect();
    let frontage: i64 = (0..pts.len())
        .filter(|&i| front[i])
        .map(|i| edge_len(pts, i))
        .sum();
    let (w, d) = (profile.rect_width, profile.rect_depth);
    if frontage < w {
        return Err(ChordRefusal::Frontage);
    }
    if twice_area(pts) < 2 * w as i128 * d as i128 {
        return Err(ChordRefusal::Area);
    }
    if oriented_box(pts, shape).is_none() || rect_fit(pts, &front, w, d, rect).is_none() {
        return Err(ChordRefusal::Rectangle);
    }
    Ok(())
}

// The two parts of `part` cut by `chord`, tested, with its built parcels dealt out. Part 0
// runs from the corner point to the far end, part 1 from the far end to the corner point;
// part `k`'s key is `mix(K ^ mix(0xC0E0 + k))` for the cut block's key `K`.
fn split_at(
    part: &Part,
    chord: &Chord,
    profile: &Profile,
    rect: &mut RectScratch,
    shape: &mut ShapeScratch,
) -> Result<[Part; 2], ChordRefusal> {
    let block = &part.block;
    let n = block.outline().len();
    let (p, k) = (chord.at as usize, chord.edge as usize);
    let keys = [0u64, 1].map(|i| mix(block.key() ^ mix(0xC0E0 + i)));
    let [mut x, mut y] = match chord.end_vertex {
        Some(h) => {
            let h = h as usize;
            [
                written(part, p, h, None, None, true, keys[0]),
                written(part, h, p, None, None, true, keys[1]),
            ]
        }
        None => [
            written(part, p, k, None, Some(chord.end), true, keys[0]),
            written(
                part,
                (k + 1) % n,
                p,
                Some((chord.end, k)),
                None,
                true,
                keys[1],
            ),
        ],
    };
    for (input, _) in [&x, &y] {
        if !is_simple(&input.outline) || twice_area(&input.outline) <= 0 {
            return Err(ChordRefusal::NotSimple);
        }
    }
    for (input, _) in [&x, &y] {
        root_tests(input, profile, rect, shape)?;
    }
    // `O(b n)` for `b` built parcels
    for b in block.built() {
        let home = match (
            polygons_overlap(&x.0.outline, &b.polygon),
            polygons_overlap(&y.0.outline, &b.polygon),
        ) {
            (true, true) => return Err(ChordRefusal::BuiltOnChord),
            (false, false) => return Err(ChordRefusal::BuiltInNoPart),
            (true, false) => &mut x.0,
            (false, true) => &mut y.0,
        };
        home.built.push(BuiltParcel {
            polygon: b.polygon.clone(),
        });
    }
    Ok([normal(x.0, x.1)?, normal(y.0, y.1)?])
}

// The other copy of chord edge `edge` of part `i`, when the chord's far end `q` is a new point
// on it: the part that holds the edge the other way round, with `q` put into it, so the
// chord's two copies keep the same points. `O(N)` for the parts' `N` vertices.
fn other_copy(
    parts: &[Part],
    i: usize,
    edge: usize,
    q: Point,
) -> Result<Option<(usize, Part)>, ChordRefusal> {
    let (a, b) = parts[i].block.edge(edge);
    for (j, part) in parts.iter().enumerate().filter(|&(j, _)| j != i) {
        let n = part.block.outline().len();
        let Some(e) = (0..n).find(|&e| part.block.edge(e) == (b, a)) else {
            continue;
        };
        let (mut input, chord) = written(
            part,
            (e + 1) % n,
            e,
            Some((q, e)),
            None,
            false,
            part.block.key(),
        );
        input.built = part.block.built().to_vec();
        if !is_simple(&input.outline) {
            return Err(ChordRefusal::NotSimple);
        }
        return Ok(Some((j, normal(input, chord)?)));
    }
    Ok(None)
}

// The vertex of `pts` at point `q`. `O(n)`.
fn vertex_of(pts: &[Point], q: Point) -> Option<usize> {
    pts.iter().position(|&v| v == q)
}

/// `block` cut at each of its live marks `marks` (from [`live_marks`] on this block), in
/// outline order, by the chord from the corner point along the bisector to the first point of
/// the outline (rule 5). A mark is cut in the part that holds its rounding, so a later chord
/// ends on an earlier one and chords never cross; a chord's far end on an earlier chord is put
/// into both of that chord's copies. The chord is not made, and the land stays whole there,
/// when [`chord`] refuses it, a part is no simple polygon of positive area, a part fails the
/// root's tests 1 to 3 of section 8.5 for `profile`, or a built parcel shares area with both
/// parts (or with neither). Each built parcel goes to the part it shares area with. With no
/// chord made the block comes back whole, byte for byte.
///
/// Per live mark: `O(N)` to find the part holding it (`N` the parts' vertices), `O(n)` for the
/// ray, `O(n^2)` at worst for the parts' simple tests, `O(n log n)` for the root tests and
/// `O(b n)` to deal `b` built parcels. Called once per block cut, never per tick.
pub fn corner_parts(block: Block, marks: &[LiveMark], profile: &Profile) -> CornerParts {
    let mut refused = Vec::new();
    // each mark by its points, since the parts number their vertices anew
    let by_points: Vec<[Point; 3]> = (marks.iter())
        .map(|m| [m.first, m.at, m.last].map(|v| block.outline()[v as usize]))
        .collect();
    let flags = vec![false; block.outline().len()];
    let mut parts = vec![Part {
        block,
        chord: flags,
    }];
    let (mut rect, mut shape) = (RectScratch::default(), ShapeScratch::default());
    for (mark, points) in marks.iter().zip(&by_points) {
        let found = parts.iter().enumerate().find_map(|(i, part)| {
            let [f, at, l] = points.map(|q| vertex_of(part.block.outline(), q));
            Some((i, f?, at?, l?))
        });
        // a rounding no part holds whole was cut by an earlier chord (marks of a block are
        // made one or lie apart, so this does not happen)
        let Some((i, f, at, l)) = found else {
            continue;
        };
        let local = LiveMark {
            first: f as u32,
            at: at as u32,
            last: l as u32,
            ..*mark
        };
        let made = chord(&parts[i].block, &local).and_then(|c| {
            let halves = split_at(&parts[i], &c, profile, &mut rect, &mut shape)?;
            let on_chord = c.end_vertex.is_none() && parts[i].chord[c.edge as usize];
            let copy = if on_chord {
                other_copy(&parts, i, c.edge as usize, c.end)?
            } else {
                None
            };
            Ok((halves, copy))
        });
        match made {
            Ok((halves, copy)) => {
                if let Some((j, other)) = copy {
                    parts[j] = other;
                }
                parts.splice(i..=i, halves);
            }
            Err(why) => refused.push((points[1], why)),
        }
    }
    let parts = (parts.into_iter())
        .map(|part| CornerPart {
            chord_edges: (0..part.chord.len() as u32)
                .filter(|&e| part.chord[e as usize])
                .collect(),
            block: part.block,
        })
        .collect();
    CornerParts { parts, refused }
}

#[cfg(test)]
pub(in crate::simulation::parcels) mod fixtures;
#[cfg(test)]
pub(in crate::simulation::parcels) mod tests;
