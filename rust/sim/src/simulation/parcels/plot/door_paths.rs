// SPDX-License-Identifier: GPL-3.0-or-later

//! A path to every walked door (`PARCEL-13` round P13m, `docs/parcels.md` sections 21.3 and
//! 21.5): the house, shop and row-house recipes pave a concrete path [`PATH_WIDTH_MM`] wide from
//! the plot's paving to each walked door of the building they do not serve otherwise (a house's
//! back or side door, a shop's staff door), along the building's faces. Walkers keep the main
//! entrance: a path is paving, with no way of its own.
//!
//! **The rule, in `R`'s frame** (`a` along the street, `b` back from the street line,
//! millimetres). The *ring* is the strip [`PATH_WIDTH_MM`] wide just outside the building box
//! `[k0, b0, k1, b1]`, flush with its faces: the front side `[k0, b0 - h, k1, b0]`, the right
//! `[k1, b0, k1 + h, b1]`, the back `[k0, b1, k1, b1 + h]`, the left `[k0 - h, b0, k0, b1]`, and
//! the four corner squares, measured round the box by one coordinate `u` (front, right, back,
//! left, `+u` from the front's left end towards its right). The box holds every wall of the
//! model, so the ring crosses none.
//!
//! 1. **The door's face** by its forward `(fa, fb)`: front when `-fb >= |fa|`, back when `fb >=
//!    |fa|`, else right (`fa > 0`) or left (the industry recipe's loading-door rule). Its *foot*
//!    is its point projected on that face of the box, clamped to the face; its *cell* the ring's
//!    stretch `h` long centred on the foot.
//! 2. **The paving** the ring meets: every surface of the layout (and every path laid before,
//!    in the manifest's order) that overlaps a ring piece with positive area, as an interval of
//!    `u` (a corner is whole). A door whose cell meets one is reached: no path.
//! 3. **Which way round**: from the cell, `+u` to the start of the nearest paving and `-u` to
//!    the end of the nearest, the shorter (the ring's length between); a tie goes `+u`. The path
//!    is the ring's stretch from the far end of the cell to that paving, a corner square
//!    whole, each corner joined to the side beside it (at most five rectangles), none
//!    overlapping the paving. Where the paving met lies in a corner square, spanning it across
//!    one axis, the square's free part is laid too, so the path meets the paving along a whole
//!    edge and leaves no notch of ground (the user's "no asphalt should be island", 2026-12-09:
//!    every path shares an edge with the paving it joins).
//! 4. **The porch**: where the door stands inside the box's face, the strip `h` wide from the
//!    door straight to the face (21.3 step 6's form).
//! 5. **Walls and fences** (the rule the user's remark of 2026-12-09 asked for, every kind): the
//!    test strip, `h` wide from [`super::DOOR_RECESS_MM`] out of the door straight through the
//!    ring to its outer line, and every rectangle of the path may not hold, strictly inside, a
//!    point of an edge of the model's yard walls (`AssetEntry::walls`: the outer rings and the
//!    solids, which hold a row house's garden fences). A door whose path would cross one gets
//!    no path and no porch, and no refusal: the building is served as before and the door stays
//!    as the model has it (a row house's back door inside its fenced garden). Exact; the way is
//!    not searched for another way round.
//!
//! The ring lies inside `R` whenever the recipe's side gaps and rear gap are at least `h` (2 m
//! and 3 m for houses and shops, 2 m for row houses): no recipe rectangle grows. Bounds:
//! reading `O(anchors + wall points)` once per asset; a layout's paths `O(d (s + w))` for `d`
//! doors, `s` surfaces and `w` wall edges, made once per layout at the asset's registration;
//! allocation only for the rectangles pushed.

use super::inputs::{crosses_open, turn};
use crate::assets::{Anchor, AssetEntry};

/// A path's width, millimetres (the brief's 1.2 m, a walk's width).
pub const PATH_WIDTH_MM: i64 = super::WALK_WIDTH_MM;

// The ring's eight pieces in `u` order: front, its right corner, right, its back corner, back,
// its left corner, left, its front corner.
const PIECES: usize = 8;

/// The face of the building box a walked door opens on, seen from the street.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Face {
    /// `-fb >= |fa|`.
    Front,
    /// `fa > 0`, not front or back.
    Right,
    /// `fb >= |fa|`.
    Back,
    /// `fa < 0`, not front or back.
    Left,
}

/// One walked door a recipe paves to, in the need's frame `(along, back)` from the asset's
/// origin, millimetres.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalkedDoor {
    /// The door's name, as the manifest states it.
    pub name: String,
    /// Its point rounded to the millimetre (halves away from zero).
    pub point: [i64; 2],
    /// The face it opens on.
    pub face: Face,
}

/// What the path rule reads of an asset, once ([`DoorPaths::read`]): the walked doors a recipe
/// paves to and the model's yard walls in the need's frame, millimetres. Empty for an asset
/// that states no such door, which then gives the plot it gave before, to the bit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DoorPaths {
    doors: Vec<WalkedDoor>,
    // the yard's walls (`AssetWalls::yard`), each point rounded to the millimetre and turned
    rings: Vec<Vec<[i64; 2]>>,
}

/// Why a walked door has no path (round P13m): the wall ring whose edge its way crosses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Blocked {
    /// The index of the ring in the yard's walls (`AssetEntry::walls`' `yard()`, outer rings
    /// first, then the solids).
    pub ring: usize,
}

impl DoorPaths {
    /// The walked doors of `entry` (`AssetManifest::walked_doors`) that `paved` picks (a house's
    /// and a shop's: every one but the main entrance; a row house's: its service doors), each
    /// with its face by its forward, and the yard's walls, read for the frontage `front`.
    /// Nothing is read for an asset without such a door. O(anchors + wall points), once per
    /// asset.
    pub fn read(entry: &AssetEntry, front: [i8; 2], paved: impl Fn(&Anchor) -> bool) -> DoorPaths {
        let fi = front.map(i64::from);
        let ff = front.map(f64::from);
        let mm = |v: f32| (f64::from(v) * 1000.0).round() as i64;
        let doors: Vec<WalkedDoor> = (entry.manifest.walked_doors())
            .filter(|a| paved(a))
            .map(|a| {
                let [fa, fb] = turn(ff, [a.forward[0], a.forward[2]].map(f64::from));
                let face = if -fb >= fa.abs() {
                    Face::Front
                } else if fb >= fa.abs() {
                    Face::Back
                } else if fa > 0.0 {
                    Face::Right
                } else {
                    Face::Left
                };
                WalkedDoor {
                    name: a.name.clone(),
                    point: turn(fi, [mm(a.position[0]), mm(a.position[2])]),
                    face,
                }
            })
            .collect();
        if doors.is_empty() {
            return DoorPaths::default();
        }
        let rings = (entry.walls.iter())
            .flat_map(|walls| walls.yard())
            .map(|ring| {
                (ring.iter())
                    .map(|v| turn(fi, [mm(v[0]), mm(v[1])]))
                    .collect()
            })
            .collect();
        DoorPaths { doors, rings }
    }

    /// The walked doors the recipe paves to.
    pub fn doors(&self) -> &[WalkedDoor] {
        &self.doors
    }

    /// Whether the asset states no walked door to pave to.
    pub fn is_empty(&self) -> bool {
        self.doors.is_empty()
    }

    /// The paths of every door (the module's rule) for a layout whose asset origin stands at
    /// `origin` in `R` and whose building box is `building` (`[k0, b0, k1, b1]` in `R`),
    /// `paving` the layout's surfaces' rectangles: each path's rectangles appended to `out` by
    /// `push(rect)`, the porch first, and for each door `Ok(rectangles)` or the ring that stops
    /// it, in the doors' order, through `each`. A door reached by paving has `Ok(0)` (its porch
    /// alone when it stands behind its face). O(doors × (surfaces + wall edges)).
    pub fn pave(
        &self,
        origin: [i64; 2],
        building: [i64; 4],
        paving: &[[i64; 4]],
        mut push: impl FnMut([i64; 4]),
        mut each: impl FnMut(&WalkedDoor, Result<usize, Blocked>),
    ) {
        // paths laid so far count as paving for the doors after them
        let mut laid: Vec<[i64; 4]> = Vec::new();
        for door in &self.doors {
            let at = [origin[0] + door.point[0], origin[1] + door.point[1]];
            let ring = Ring::of(building);
            let mut rects = [[0i64; 4]; 7];
            let mut n = 0;
            let porch = porch(building, at, door.face);
            if let Some(porch) = porch {
                rects[n] = porch;
                n += 1;
            }
            let way = ring.way(at, door.face, paving.iter().chain(&laid));
            for rect in way.iter().flatten() {
                rects[n] = *rect;
                n += 1;
            }
            let mut tested = rects[..n]
                .iter()
                .copied()
                .chain([test_strip(building, at, door.face)]);
            let blocked = tested.find_map(|rect| {
                (self.rings.iter()).position(|ring| {
                    (0..ring.len()).any(|i| {
                        let (p, q) = (ring[i], ring[(i + 1) % ring.len()]);
                        let shift = |v: [i64; 2]| [v[0] + origin[0], v[1] + origin[1]];
                        crosses_open(shift(p), shift(q), rect)
                    })
                })
            });
            if let Some(ring) = blocked {
                each(door, Err(Blocked { ring }));
                continue;
            }
            let paths = n - usize::from(porch.is_some());
            for rect in &rects[..n] {
                push(*rect);
                laid.push(*rect);
            }
            each(door, Ok(paths));
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl DoorPaths {
    // The given doors with no walls, for tests by coordinates.
    #[cfg(test)]
    pub(super) fn of(doors: Vec<WalkedDoor>) -> DoorPaths {
        DoorPaths {
            doors,
            rings: Vec::new(),
        }
    }

    // The yard's walls as read, turned to the need's frame.
    #[cfg(test)]
    pub(super) fn rings(&self) -> &[Vec<[i64; 2]>] {
        &self.rings
    }
}

#[cfg(test)]
pub(super) mod fixtures;
#[cfg(test)]
pub(super) mod tests;

// The porch of step 4: the strip `h` wide from a door standing inside the box's face straight to
// the face; none for a door on or outside it. O(1).
fn porch(building: [i64; 4], [a, b]: [i64; 2], face: Face) -> Option<[i64; 4]> {
    let [k0, b0, k1, b1] = building;
    let h = PATH_WIDTH_MM / 2;
    let rect = match face {
        Face::Front => [a - h, b0, a + h, b],
        Face::Back => [a - h, b, a + h, b1],
        Face::Right => [a, b - h, k1, b + h],
        Face::Left => [k0, b - h, a, b + h],
    };
    (rect[0] < rect[2] && rect[1] < rect[3]).then_some(rect)
}

// The wall test's strip of step 5: `h` wide, from `DOOR_RECESS_MM` out of the door straight
// through the ring to its outer line; empty (no inside) where that is nothing. O(1).
fn test_strip(building: [i64; 4], [a, b]: [i64; 2], face: Face) -> [i64; 4] {
    let [k0, b0, k1, b1] = building;
    let (h, r, w) = (PATH_WIDTH_MM / 2, super::DOOR_RECESS_MM, PATH_WIDTH_MM);
    match face {
        Face::Front => [a - h, b0 - w, a + h, b - r],
        Face::Back => [a - h, b + r, a + h, b1 + w],
        Face::Right => [a + r, b - h, k1 + w, b + h],
        Face::Left => [k0 - w, b - h, a - r, b + h],
    }
}

// The ring round a building box: its eight pieces, each `[a0, b0, a1, b1]`, and where each
// starts along `u`.
struct Ring {
    pieces: [[i64; 4]; PIECES],
    start: [i64; PIECES + 1],
}

impl Ring {
    fn of([k0, b0, k1, b1]: [i64; 4]) -> Ring {
        let h = PATH_WIDTH_MM;
        let pieces = [
            [k0, b0 - h, k1, b0],
            [k1, b0 - h, k1 + h, b0],
            [k1, b0, k1 + h, b1],
            [k1, b1, k1 + h, b1 + h],
            [k0, b1, k1, b1 + h],
            [k0 - h, b1, k0, b1 + h],
            [k0 - h, b0, k0, b1],
            [k0 - h, b0 - h, k0, b0],
        ];
        let (w, d) = (k1 - k0, b1 - b0);
        let lengths = [w, h, d, h, w, h, d, h];
        let mut start = [0; PIECES + 1];
        for i in 0..PIECES {
            start[i + 1] = start[i] + lengths[i];
        }
        Ring { pieces, start }
    }

    fn perimeter(&self) -> i64 {
        self.start[PIECES]
    }

    // The `u` of a point of piece `i` at `a` (along a side running in `a`) or `b`: the sides run
    // `+a` (front), `+b` (right), `-a` (back), `-b` (left).
    fn u_of(&self, i: usize, [a, b]: [i64; 2]) -> i64 {
        let [a0, b0, a1, b1] = self.pieces[i];
        let local = match i {
            0 => a.clamp(a0, a1) - a0,
            2 => b.clamp(b0, b1) - b0,
            4 => a1 - a.clamp(a0, a1),
            6 => b1 - b.clamp(b0, b1),
            _ => 0,
        };
        self.start[i] + local
    }

    // The `u` interval `[lo, hi]` of a rectangle's overlap with piece `i` (positive area), a
    // corner whole.
    fn overlap(&self, i: usize, r: &[i64; 4]) -> Option<(i64, i64)> {
        let p = self.pieces[i];
        let (x0, y0, x1, y1) = (
            r[0].max(p[0]),
            r[1].max(p[1]),
            r[2].min(p[2]),
            r[3].min(p[3]),
        );
        if x0 >= x1 || y0 >= y1 {
            return None;
        }
        Some(match i {
            0 => (self.u_of(0, [x0, 0]), self.u_of(0, [x1, 0])),
            2 => (self.u_of(2, [0, y0]), self.u_of(2, [0, y1])),
            4 => (self.u_of(4, [x1, 0]), self.u_of(4, [x0, 0])),
            6 => (self.u_of(6, [0, y1]), self.u_of(6, [0, y0])),
            _ => (self.start[i], self.start[i + 1]),
        })
    }

    // Step 3: the path's rectangles from the door at `at` on `face` to the nearest paving, `None`
    // entries unused; all `None` when the door's cell meets paving (or the ring meets none).
    fn way<'a>(
        &self,
        at: [i64; 2],
        face: Face,
        paving: impl Iterator<Item = &'a [i64; 4]> + Clone,
    ) -> [Option<[i64; 4]>; 6] {
        let side = match face {
            Face::Front => 0,
            Face::Right => 2,
            Face::Back => 4,
            Face::Left => 6,
        };
        let p = self.perimeter();
        let half = PATH_WIDTH_MM / 2;
        let foot = self.u_of(side, at);
        let (cell_lo, cell_hi) = (foot - half, foot + half);
        // the paving's intervals; the nearest start after the cell and end before it, cyclic
        let (mut ahead, mut behind) = (i64::MAX, i64::MAX);
        for rect in paving.clone() {
            for i in 0..PIECES {
                let Some((lo, hi)) = self.overlap(i, rect) else {
                    continue;
                };
                // the interval meets the cell, on the cycle: the door is reached
                for shift in [-p, 0, p] {
                    if lo + shift < cell_hi && hi + shift > cell_lo {
                        return [None; 6];
                    }
                }
                ahead = ahead.min((lo - cell_hi).rem_euclid(p));
                behind = behind.min((cell_lo - hi).rem_euclid(p));
            }
        }
        if ahead == i64::MAX {
            return [None; 6];
        }
        let (lo, hi) = if ahead <= behind {
            (cell_lo, cell_hi + ahead)
        } else {
            (cell_lo - behind, cell_hi)
        };
        let stretch = self.stretch(lo, hi);
        let mut out = [None; 6];
        out[..5].copy_from_slice(&stretch);
        // the paving met in a corner square: the corner's free part joins the path to it
        let corner = if ahead <= behind {
            (1..PIECES)
                .step_by(2)
                .find(|&i| self.start[i] == hi.rem_euclid(p))
        } else {
            (1..PIECES)
                .step_by(2)
                .find(|&i| self.start[i + 1] % p == lo.rem_euclid(p))
        };
        let end = if ahead <= behind {
            stretch.iter().flatten().last()
        } else {
            stretch.iter().flatten().next()
        };
        if let (Some(i), Some(&end)) = (corner, end)
            && let Some(free) = self.corner_free(i, paving)
            && shared_edge(free, end) > 0
        {
            out[5] = Some(free);
        }
        out
    }

    // The part of corner square `i` the paving leaves free, when the paving's overlaps with it
    // span the square across one axis and leave one rectangle at one end of the other: the
    // square less them. `None` otherwise (the path then stops at the corner). O(surfaces).
    fn corner_free<'a>(
        &self,
        i: usize,
        paving: impl Iterator<Item = &'a [i64; 4]>,
    ) -> Option<[i64; 4]> {
        let c = self.pieces[i];
        let (mut lo, mut hi) = ([i64::MAX; 2], [i64::MIN; 2]);
        let mut full = [true; 2];
        for r in paving {
            let o = [
                r[0].max(c[0]),
                r[1].max(c[1]),
                r[2].min(c[2]),
                r[3].min(c[3]),
            ];
            if o[0] >= o[2] || o[1] >= o[3] {
                continue;
            }
            for k in 0..2 {
                lo[k] = lo[k].min(o[k]);
                hi[k] = hi[k].max(o[k + 2]);
                full[1 - k] &= o[k] == c[k] && o[k + 2] == c[k + 2];
            }
        }
        // `full[k]`: every overlap spans the square across axis `1 - k`, so axis `k` is cut
        (0..2).find(|&k| full[k] && lo[k] <= hi[k]).and_then(|k| {
            let mut free = c;
            if lo[k] > c[k] && hi[k] == c[k + 2] {
                free[k + 2] = lo[k];
            } else if lo[k] == c[k] && hi[k] < c[k + 2] {
                free[k] = hi[k];
            } else {
                return None;
            }
            Some(free)
        })
    }

    // The ring's stretch `[lo, hi]` of `u` (may wrap the cycle) as rectangles: each piece's part
    // of it, a corner whole, each corner joined to the piece before it along the stretch (else
    // after it). At most five.
    fn stretch(&self, lo: i64, hi: i64) -> [Option<[i64; 4]>; 5] {
        let p = self.perimeter();
        // the pieces in the stretch's order from the piece holding `lo`, with their parts
        let mut parts: [Option<[i64; 4]>; PIECES + 1] = [None; PIECES + 1];
        let first = (0..PIECES)
            .find(|&i| lo.rem_euclid(p) < self.start[i + 1])
            .unwrap_or(0);
        let base = lo - lo.rem_euclid(p);
        for (k, part) in parts.iter_mut().enumerate() {
            let i = (first + k) % PIECES;
            let lap = base + p * i64::from(first + k >= PIECES);
            let (s0, s1) = (lap + self.start[i], lap + self.start[i + 1]);
            let (u0, u1) = (lo.max(s0), hi.min(s1));
            if u0 >= u1 {
                continue;
            }
            *part = Some(match i {
                1 | 3 | 5 | 7 => self.pieces[i],
                _ => self.side_part(i, u0 - lap, u1 - lap),
            });
        }
        // join each corner to its neighbour along the stretch: the union shares a band
        let mut out = [None; 5];
        let mut n = 0;
        let mut k = 0;
        while k <= PIECES {
            let Some(mut rect) = parts[k] else {
                k += 1;
                continue;
            };
            let corner = |k: usize| (first + k) % PIECES % 2 == 1;
            let next = if k < PIECES { parts[k + 1] } else { None };
            if let Some(next) = next
                && (corner(k) || corner(k + 1))
            {
                rect = union(rect, next);
                k += 1;
            }
            if n < out.len() {
                out[n] = Some(rect);
                n += 1;
            }
            k += 1;
        }
        out
    }

    // A side piece's part between `u0` and `u1` (within the side).
    fn side_part(&self, i: usize, u0: i64, u1: i64) -> [i64; 4] {
        let [a0, b0, a1, b1] = self.pieces[i];
        let (l0, l1) = (u0 - self.start[i], u1 - self.start[i]);
        match i {
            0 => [a0 + l0, b0, a0 + l1, b1],
            2 => [a0, b0 + l0, a1, b0 + l1],
            4 => [a1 - l1, b0, a1 - l0, b1],
            _ => [a0, b1 - l1, a1, b1 - l0],
        }
    }
}

/// The length of the edge two rectangles `[a0, b0, a1, b1]` share: positive when they touch
/// along a side (not only at a corner) without overlapping; 0 otherwise. O(1).
pub fn shared_edge(r: [i64; 4], s: [i64; 4]) -> i64 {
    let span = |a0: i64, a1: i64, b0: i64, b1: i64| (a1.min(b1) - a0.max(b0)).max(0);
    if r[2] == s[0] || s[2] == r[0] {
        span(r[1], r[3], s[1], s[3])
    } else if r[3] == s[1] || s[3] == r[1] {
        span(r[0], r[2], s[0], s[2])
    } else {
        0
    }
}

// The bounding rectangle of two rectangles that share an edge and a band: their union.
fn union(r: [i64; 4], s: [i64; 4]) -> [i64; 4] {
    [
        r[0].min(s[0]),
        r[1].min(s[1]),
        r[2].max(s[2]),
        r[3].max(s[3]),
    ]
}
