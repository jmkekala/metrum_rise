// SPDX-License-Identifier: GPL-3.0-or-later

//! Open land's street sides, read off the store's curb (`docs/parcels.md` section 20.32, round
//! U3): what the zoning tool and the line step ask of open land instead of the store's blocks of
//! large land, so nothing they find ends or changes at a world cell line.
//!
//! **A side of open land** is a run of street edges of large land's curb from node to node
//! (rule 3 of 20.32): the curb of the cell of one street edge, followed both ways from stretch to
//! stretch across cell lines (a stretch's last point is the next one's first, and each names the
//! other's chain edge there: [`Stretch::runs_on_into`], the link the maker of zoned blocks
//! follows), and round a road end's cap (the cap's edges are land on large land, section 3.8;
//! the side goes on in the street edge after them, the road's other side, as round F6's run
//! does), and round a turning circle: over its fillet into the rim and over the other fillet into
//! the road's other side (`ROAD-149`), each fillet passed as a cap is. It stops at any other curb
//! return (a node), at a land edge that is no cap (a road that stops being a street), and where
//! the chains do not link. A side all round a ring of street edges is
//! a ring. The edges are given in the run's order, the land on the left: against the curb's own
//! direction (the road on its left). Where it went round a cap the side is broken
//! ([`OpenSide::breaks`]): the drag's run goes on round a road end, a Block click's street side
//! ends there (section 3.9: a side ends at a node or a road end).
//!
//! **Bound.** Finding the street edges round a point reads the curb of the cells a box touches
//! (at most four for a box under a cell's side). A side reads the cells it runs through and, at
//! each stretch's end, the curb of the cells holding that end (two, or four at a cell's corner):
//! `O(e + x s)` for its `e` edges and the `s` stretches of the cells read at its `x` crossings.
//! Nothing outside the side and the cells round the point is read; no state is kept.

use super::super::geom::{cmp_products, cross, dot, len2, sub};
use super::super::types::{EdgeKind, Point};
use super::curb::{Stretch, cells_of};
use super::store::BlockStore;
use std::cmp::Ordering;

// The most edges a side walks one way: a guard against a malformed curb, never reached by a
// street (a side of 65,536 thinned edges would be hundreds of kilometres long).
const MOST_EDGES: usize = 1 << 16;

/// A street edge of open land's curb: the world cell whose curb holds it, the stretch and the
/// edge in that curb. Valid for the store it was read from until the store's next update.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OpenStreet {
    cell: (i32, i32),
    stretch: u32,
    edge: u32,
}

/// One street side of open land (module documentation).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenSide {
    /// The street edges in the run's order (the land on the left), world millimetres: each
    /// edge's start and end.
    pub edges: Vec<[Point; 2]>,
    /// The curb's street edge of each of `edges`.
    pub streets: Vec<OpenStreet>,
    /// Whether the side is a whole ring: its last edge runs on into its first, with no cap
    /// between.
    pub ring: bool,
    /// The indices of `edges` that begin a street side after a road end's cap, ascending: the
    /// side's pieces between road ends.
    pub breaks: Vec<usize>,
    /// The world cells whose curb the walk read, each counted once per reading.
    pub cells_read: u32,
}

impl OpenSide {
    /// The side's least street edge: one name for the side whichever edge it was found from.
    /// `O(e)`.
    pub fn least(&self) -> Option<OpenStreet> {
        self.streets.iter().copied().min()
    }

    /// The ranges of `edges` between road ends ([`OpenSide::breaks`]), in order. `O(b)`.
    pub fn pieces(&self) -> Vec<std::ops::Range<usize>> {
        let mut starts = vec![0];
        starts.extend(self.breaks.iter().copied());
        starts.push(self.edges.len());
        starts.windows(2).map(|w| w[0]..w[1]).collect()
    }

    /// The side with a ring's edges turned to start at a fixed edge, whichever edge it was found
    /// from: at its first road end when it has one (so no piece between road ends is parted at
    /// the start), else at its least street edge ([`Self::least`]). A side that is no ring is
    /// given as it is. `O(e)`.
    pub fn canonical(self) -> OpenSide {
        if !self.ring || self.edges.is_empty() {
            return self;
        }
        let n = self.edges.len();
        let start = match self.breaks.first() {
            Some(&b) => b,
            None => (0..n).min_by_key(|&k| self.streets[k]).unwrap_or(0),
        };
        let mut edges = self.edges;
        let mut streets = self.streets;
        edges.rotate_left(start);
        streets.rotate_left(start);
        // the ring's start was no road end (a ring has no cap between its last edge and first)
        let mut breaks: Vec<usize> = (self.breaks.iter())
            .map(|&b| (b + n - start) % n)
            .filter(|&b| b != 0)
            .collect();
        breaks.sort_unstable();
        OpenSide {
            edges,
            streets,
            ring: true,
            breaks,
            cells_read: self.cells_read,
        }
    }

    /// On a ring with road ends: the first edge of the piece between road ends that holds edge
    /// `k` and the first edge of the piece after it, read round the ring's start (which is the
    /// edge the walk began at, no road end). `O(b)`.
    pub fn piece_round(&self, k: usize) -> (usize, usize) {
        let b = &self.breaks;
        let first = b.iter().rev().find(|&&x| x <= k).or(b.last()).copied().unwrap_or(0);
        let next = b.iter().find(|&&x| x > k).or(b.first()).copied().unwrap_or(0);
        (first, next)
    }

    /// The piece of the side between road ends that holds edge `k`, as a side of its own: on a
    /// ring with road ends the piece read round the ring's start, never a ring itself; a ring
    /// with no road end is given whole. `O(e)`.
    pub fn piece_of(&self, k: usize) -> OpenSide {
        let n = self.edges.len();
        if self.ring && !self.breaks.is_empty() {
            let (first, next) = self.piece_round(k);
            let count = (next + n - first - 1) % n + 1;
            let at = |j: usize| (first + j) % n;
            return OpenSide {
                edges: (0..count).map(|j| self.edges[at(j)]).collect(),
                streets: (0..count).map(|j| self.streets[at(j)]).collect(),
                ring: false,
                breaks: Vec::new(),
                cells_read: self.cells_read,
            };
        }
        let range = (self.pieces().into_iter())
            .find(|r| r.contains(&k))
            .unwrap_or(0..self.edges.len());
        OpenSide {
            edges: self.edges[range.clone()].to_vec(),
            streets: self.streets[range].to_vec(),
            ring: self.ring,
            breaks: Vec::new(),
            cells_read: self.cells_read,
        }
    }
}

// The squared distance from `q` to the segment from `a` to `b`, as a fraction.
fn dist2(a: Point, b: Point, q: Point) -> (i128, i128) {
    let d = sub(b, a);
    let (l2, t) = (len2(d), dot(sub(q, a), d));
    if t <= 0 {
        (len2(sub(q, a)), 1)
    } else if t >= l2 {
        (len2(sub(q, b)), 1)
    } else {
        let c = cross(d, sub(q, a));
        (c * c, l2)
    }
}

impl BlockStore {
    // The stretch of `at`.
    fn open_stretch(&self, at: OpenStreet) -> Option<&Stretch> {
        (self.held_curb(at.cell)?.stretches).get(at.stretch as usize)
    }

    /// Whether point `q` (world millimetres) lies on open land by the curb within `reach` of it:
    /// `Some(true)` when `q` lies strictly on the land side of the curb's point nearest it (exact
    /// squared distances, every edge of the cells the box of `q` grown by `reach` touches; the
    /// curb runs with the road on its left), `Some(false)` when it is on the road's side or on
    /// the curb. Where that point is a corner between two edges, `q` is on the outside of the
    /// turn: the land's when the curb turns left there, round a road's end or a turning circle's
    /// rim (`ROAD-149`). `None` when no edge lies within `reach` or the nearest corner has one
    /// edge. What a load asks of a saved built parcel on open land (section 20.32, round
    /// U4). `O(c + E)` for the `c` cells and their `E` curb edges; no allocation.
    pub fn open_land_at(&self, q: Point, reach: i64) -> Option<bool> {
        let area = [q[0] - reach, q[1] - reach, q[0] + reach, q[1] + reach];
        // The nearest place's side inside an edge, or at a corner the edges into and out of it.
        enum Near {
            Side(bool),
            Corner(Point, [Option<Point>; 2]),
        }
        let mut best: Option<((i128, i128), Near)> = None;
        for cell in cells_of(self.frame(), area, 0) {
            let Some(curb) = self.held_curb(cell) else {
                continue;
            };
            for st in &curb.stretches {
                for e in 0..st.edges.len() {
                    let (a, b) = (st.points[e], st.end(e));
                    let d = sub(b, a);
                    let (l2, t) = (len2(d), dot(sub(q, a), d));
                    let (dist, near) = if t <= 0 {
                        (dist2(a, b, q), Near::Corner(a, [None, Some(d)]))
                    } else if t >= l2 {
                        (dist2(a, b, q), Near::Corner(b, [Some(d), None]))
                    } else {
                        let c = cross(d, sub(q, a));
                        ((c * c, l2), Near::Side(c < 0))
                    };
                    match &mut best {
                        Some((least, held)) => {
                            match cmp_products(dist.0, least.1, least.0, dist.1) {
                                Ordering::Less => best = Some((dist, near)),
                                // the corner's other edge
                                Ordering::Equal => {
                                    if let (Near::Corner(at, runs), Near::Corner(p, [into, out])) =
                                        (held, near)
                                        && *at == p
                                    {
                                        *runs = [runs[0].or(into), runs[1].or(out)];
                                    }
                                }
                                Ordering::Greater => {}
                            }
                        }
                        None => best = Some((dist, near)),
                    }
                }
            }
        }
        let (dist, near) = best?;
        let r = i128::from(reach) * i128::from(reach);
        if cmp_products(dist.0, 1, r, dist.1) == Ordering::Greater {
            return None;
        }
        match near {
            Near::Side(land) => Some(land),
            Near::Corner(p, [Some(into), Some(out)]) if dist.0 > 0 => {
                let turn = cross(into, out);
                // a straight run's knot has the side of its edges
                Some(turn > 0 || (turn == 0 && cross(into, sub(q, p)) < 0))
            }
            Near::Corner(..) => None,
        }
    }

    /// Puts into `out` (cleared first) every street edge of open land's curb whose box meets
    /// `area` (world millimetres, `[least x, least z, greatest x, greatest z]`), with its ends in
    /// the run's order (the land on the left): by ascending cell, stretch and edge. Returns the
    /// cells read. `O(c + E)` for the `c` cells the area touches and their `E` curb edges.
    pub fn open_streets_in(&self, area: [i64; 4], out: &mut Vec<(OpenStreet, [Point; 2])>) -> u32 {
        out.clear();
        let mut read = 0;
        for cell in cells_of(self.frame(), area, 0) {
            let Some(curb) = self.held_curb(cell) else {
                continue;
            };
            read += 1;
            for (s, st) in curb.stretches.iter().enumerate() {
                for (e, edge) in st.edges.iter().enumerate() {
                    if edge.kind != EdgeKind::Street {
                        continue;
                    }
                    let (a, b) = (st.points[e], st.end(e));
                    if a[0].max(b[0]) < area[0]
                        || a[0].min(b[0]) > area[2]
                        || a[1].max(b[1]) < area[1]
                        || a[1].min(b[1]) > area[3]
                    {
                        continue;
                    }
                    let street = OpenStreet {
                        cell,
                        stretch: s as u32,
                        edge: e as u32,
                    };
                    // the run's order: against the curb's
                    out.push((street, [b, a]));
                }
            }
        }
        read
    }

    /// The street sides of open land with a street edge whose box meets `area` (world
    /// millimetres), each once, by the order of its first edge found ([`Self::open_streets_in`]),
    /// split at road ends ([`OpenSide::pieces`]); each piece's edges in the run's order. A ring
    /// starts at a fixed edge whichever edge found it ([`OpenSide::canonical`]), so its pieces
    /// and their places are the same from every area. What a line whose grown box is `area` can
    /// zone on open land (`book/lines.rs`), and the sides whose keep-empty frontage the outlines
    /// draw (section 20.32, round U4). `O(c + E)` for the cells and curb edges of the area, then
    /// `O(e + x s)` a side ([`Self::open_side`]).
    pub fn open_pieces_in(&self, area: [i64; 4]) -> Vec<Vec<[Point; 2]>> {
        let mut found = Vec::new();
        self.open_streets_in(area, &mut found);
        let mut seen = std::collections::BTreeSet::new();
        let mut out = Vec::new();
        for (street, _) in found {
            if seen.contains(&street) {
                continue;
            }
            if let Some(side) = self.open_side(street) {
                seen.extend(side.streets.iter().copied());
                let side = side.canonical();
                // each street side between road ends on its own, as its zoned land is
                out.extend(side.pieces().into_iter().map(|r| side.edges[r].to_vec()));
            }
        }
        out
    }

    /// The street edge of open land's curb nearest `at` (world millimetres, exact squared
    /// distances; the first by cell, stretch and edge on a tie) within `reach`, with its squared
    /// distance as a fraction `(num, den)`. `None` when none lies within `reach`. `O(c + E)` for
    /// the cells the box of `at` grown by `reach` touches (at most four under a cell's side) and
    /// their `E` curb edges; `buffer` is reused.
    pub fn open_street_near(
        &self,
        at: Point,
        reach: i64,
        buffer: &mut Vec<(OpenStreet, [Point; 2])>,
    ) -> Option<(OpenStreet, (i128, i128))> {
        let area = [at[0] - reach, at[1] - reach, at[0] + reach, at[1] + reach];
        self.open_streets_in(area, buffer);
        let mut best: Option<(OpenStreet, (i128, i128))> = None;
        for &(street, [a, b]) in buffer.iter() {
            let d = dist2(a, b, at);
            if best.is_none_or(|(_, b)| cmp_products(d.0, b.1, b.0, d.1) == Ordering::Less) {
                best = Some((street, d));
            }
        }
        let (street, d) = best?;
        let r = i128::from(reach) * i128::from(reach);
        (cmp_products(d.0, 1, r, d.1) != Ordering::Greater).then_some((street, d))
    }

    /// The street side of open land through `street` (module documentation). `None` for a
    /// street edge the store no longer holds. `O(e + x s)`.
    pub fn open_side(&self, street: OpenStreet) -> Option<OpenSide> {
        let seed = self.open_stretch(street)?;
        if (seed.edges.get(street.edge as usize)).is_none_or(|e| e.kind != EdgeKind::Street) {
            return None;
        }
        let mut cells_read = 1;
        // along the curb's direction (forward) and back
        let (ahead, back_to_seed) = self.walk(street, true, &mut cells_read);
        // a walk that came back round a cap is no ring: the side starts at the seed
        let ring = back_to_seed == Some(false);
        let behind = if back_to_seed.is_some() {
            Vec::new()
        } else {
            self.walk(street, false, &mut cells_read).0
        };
        // the curb's order: behind reversed, the seed, ahead, each with whether a cap lies
        // between it and the edge before it in that order; the run's order is the reverse
        let mut curb: Vec<(OpenStreet, bool)> = Vec::with_capacity(behind.len() + ahead.len() + 1);
        curb.extend(behind.iter().rev().map(|&(at, _)| (at, false)));
        curb.push((street, false));
        curb.extend(ahead.iter().copied());
        // the caps walked over going back: between `behind[m]` and the edge after it
        let b = behind.len();
        for (m, &(_, capped)) in behind.iter().enumerate() {
            if capped {
                curb[b - m].1 = true;
            }
        }
        let n = curb.len();
        let mut edges = Vec::with_capacity(n);
        let mut streets = Vec::with_capacity(n);
        for &(at, _) in curb.iter().rev() {
            let st = self.open_stretch(at)?;
            let e = at.edge as usize;
            edges.push([st.end(e), st.points[e]]);
            streets.push(at);
        }
        // a cap between curb edges `j - 1` and `j` begins a side at run edge `n - j`
        let mut breaks: Vec<usize> = (1..n).filter(|&j| curb[j].1).map(|j| n - j).collect();
        breaks.sort_unstable();
        Some(OpenSide {
            edges,
            streets,
            ring,
            breaks,
            cells_read,
        })
    }

    // The street edges after (`forward`, the curb's direction) or before `seed` on its side, in
    // walking order, each with whether a road end's cap was walked over just before it; and
    // whether the walk came back to `seed` (`Some(capped)`, `capped` when over a cap).
    fn walk(
        &self,
        seed: OpenStreet,
        forward: bool,
        cells_read: &mut u32,
    ) -> (Vec<(OpenStreet, bool)>, Option<bool>) {
        let mut out = Vec::new();
        let mut at = seed;
        while out.len() < MOST_EDGES {
            let Some(mut next) = self.curb_step(at, forward, cells_read) else {
                break;
            };
            // a road end's cap: the side goes on in the street edge after it
            let mut capped = 0;
            while self.is_cap(next) && capped < MOST_EDGES {
                match self.curb_step(next, forward, cells_read) {
                    Some(n) => next = n,
                    None => break,
                }
                capped += 1;
            }
            if next == seed {
                return (out, Some(capped > 0));
            }
            let street = (self.open_stretch(next))
                .is_some_and(|st| st.edges[next.edge as usize].kind == EdgeKind::Street);
            if !street {
                break;
            }
            out.push((next, capped > 0));
            at = next;
        }
        (out, None)
    }

    // Whether the curb edge `at` is a road end's cap, or a fillet of a turning circle whose rim
    // is a street side (`ROAD-149`): every chain edge it stands for is one's. The side goes on
    // past either and is broken there, so a circle's rim is a street side between two breaks.
    fn is_cap(&self, at: OpenStreet) -> bool {
        (self.open_stretch(at)).is_some_and(|st| {
            let edge = &st.edges[at.edge as usize];
            match edge.kind {
                EdgeKind::Land => edge.sections.iter().all(|s| s.cap),
                EdgeKind::CurbReturn => edge.sections.iter().all(|s| s.rim.is_some()),
                EdgeKind::Street => false,
            }
        })
    }

    // The curb edge after (`forward`) or before `at`: in its stretch, else in the stretch it
    // runs on into (or that runs on into it) across a cell line, found among the stretches of
    // the cells holding the stretch's end (two, or four at a cell's corner).
    fn curb_step(&self, at: OpenStreet, forward: bool, cells_read: &mut u32) -> Option<OpenStreet> {
        let st = self.open_stretch(at)?;
        let e = at.edge as usize;
        let within = if forward { st.next(e) } else { st.previous(e) };
        if let Some(e) = within {
            return Some(OpenStreet {
                edge: e as u32,
                ..at
            });
        }
        let linked = if forward {
            st.after.is_some()
        } else {
            st.before.is_some()
        };
        if !linked {
            return None;
        }
        let end = if forward {
            st.points[st.points.len() - 1]
        } else {
            st.points[0]
        };
        for cell in cells_of(self.frame(), [end[0], end[1], end[0], end[1]], 1) {
            let Some(curb) = self.held_curb(cell) else {
                continue;
            };
            *cells_read += 1;
            for (t, other) in curb.stretches.iter().enumerate() {
                if cell == at.cell && t == at.stretch as usize {
                    continue;
                }
                let found = if forward {
                    st.runs_on_into(other)
                } else {
                    other.runs_on_into(st)
                };
                if found {
                    let edge = if forward { 0 } else { other.edges.len() - 1 };
                    return Some(OpenStreet {
                        cell,
                        stretch: t as u32,
                        edge: edge as u32,
                    });
                }
            }
        }
        None
    }
}
