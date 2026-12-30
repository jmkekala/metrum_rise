// SPDX-License-Identifier: GPL-3.0-or-later

//! The pieces a square's corners do not name (`RENDER-108`, `docs/terrain.md` "The exact seam
//! mask"): the ground shader takes the exact distance to the pieces ([`EdgePiece`]) the four
//! samples around a fragment name, and a short piece, a corner between two samples or a grass
//! strip narrower than the lattice is nearest to ground whose corners all name others. The bake
//! lists, per square, every piece that may be needed in it and that no corner names.
//!
//! **What a square needs.** At a point `p` the shader asks for the nearest piece, which tells
//! paving from open ground, and on paving within [`WORN_M`] of a soft piece for the nearest bare
//! one, whose distance the worn band follows. A square whose four classes agree asks for the first
//! only where the outline passes through it: elsewhere it is all of one class.
//!
//! **Why nothing is missed.** The distance to a piece changes by at most the distance moved,
//! whatever its shape. With `c` the centre of a square of diagonal `D` and `n` the piece nearest to
//! `c`, a piece `e` nearest at some `p` of the square has
//! `|c - e| <= |p - e| + D/2 <= |p - n| + D/2 <= |c - n| + D`. That bound against the true nearest
//! piece at the centre is never wider than one over the corners' names (the least named distance
//! plus the diagonal), and holds for arcs as for segments. It is applied to the square, then to
//! its quarters. The outline passes through a square only if a piece lies within `D/2` of its centre,
//! and then every corner names a piece ([`NamingReach`](super::paving_edges::NamingReach) is more
//! than a diagonal), so the shader's first test needs no look at the list.
//!
//! `O(squares within reach of the pieces x pieces there)`.

use super::extras::crosses;
use super::graded_sites::band_span;
use super::paving_edges::{EdgePiece, NamingReach};
use super::sample::NO_SEAM;
use super::tile::Level;

/// How far into the paving the worn band reaches from a soft edge, metres (`yard_edge.gdshaderinc`).
pub(super) const WORN_M: f64 = 1.0;
/// What a list's first value counts a piece as, beside one for a seam: more than the seams a slot
/// holds at any level, as one square of `GL3` lists several hundred.
pub(super) const PIECE_COUNT: u32 = 4096;
// Two pieces this near each other's distance may both be asked for: the shader's `CELL_TIE_M`
// and the rounding of the tile's `f32` frame.
const SLACK_M: f64 = 2.0e-3;
// An outline this near a square's side does not pass through the square, metres: many yards lie on
// the lattice's own lines.
const BESIDE_M: f64 = 5.0e-4;

/// The lists' buffers, reused across tiles.
#[derive(Default)]
pub(super) struct PieceScratch {
    // Per square, at its lower corner's index, the distance from its centre to the nearest piece,
    // to the nearest bare one and to the nearest soft one.
    centres: Vec<[f64; 3]>,
    // Which squares get a list.
    needy: Vec<bool>,
    // (square, piece, distance from the square's centre)
    pairs: Vec<(u32, u32, f64)>,
    // One square's candidates: the piece, and whether it is kept.
    candidates: Vec<(u32, bool)>,
    distances: Vec<f64>,
    list: Vec<u32>,
    // Per lattice column the last square with a list and the list's start.
    last: Vec<(u32, u32)>,
    // The lists back to back, each its length then its pieces ascending; squares with equal lists
    // in a row or a column share one.
    lists: Vec<u32>,
    // Per square with a list its lower corner's index and its list's start, ascending.
    squares: Vec<(u32, u32)>,
    // Per square with a list: its seams' list's first texel (`NO_SEAM` for none), its pieces'
    // list's start and its lower corner's index.
    joined: Vec<(u32, u32, u32)>,
    merged: Vec<(u32, u32)>,
}

// What a square is, by its four corners' classes.
#[derive(Clone, Copy, PartialEq)]
enum Ground {
    Open,
    Paved,
    Mixed,
}

impl PieceScratch {
    /// Lists the pieces of `edges` the squares of the lattice `xs` x `zs` need beside those their
    /// corners name within `naming` (`names`, with the points' `classes`): the module's rule, for
    /// the squares with lower corner index `1..len - 2` on each axis, the tile's own. A coarse far
    /// tile gets none: it stores only what its samples name. The module's bound.
    pub(super) fn list(
        &mut self,
        edges: &[EdgePiece],
        (xs, zs): (&[f64], &[f64]),
        (classes, names): (&[u8], &[(u32, f64)]),
        level: Level,
        naming: NamingReach,
    ) {
        self.lists.clear();
        self.squares.clear();
        let (width, height) = (xs.len(), zs.len());
        if edges.is_empty() || matches!(level, Level::Gl3 { .. }) || width < 4 || height < 4 {
            return;
        }
        let step = xs[2] - xs[1];
        let diagonal = step * std::f64::consts::SQRT_2;
        let ground = |k: usize| {
            let four = [classes[k], classes[k + 1], classes[k + width], classes[k + width + 1]];
            match four {
                [0, 0, 0, 0] => Ground::Open,
                [a, b, c, d] if a == b && b == c && c == d => Ground::Paved,
                _ => Ground::Mixed,
            }
        };
        self.centres.clear();
        self.centres.resize(width * height, [f64::INFINITY; 3]);
        self.pairs.clear();
        // A piece farther from a square's centre is neither the nearest where the outline passes
        // through the square nor nearer than a worn band's edge anywhere in it.
        let worn_reach = WORN_M + 0.5 * diagonal + SLACK_M;
        let reach = worn_reach.max(1.5 * diagonal + SLACK_M);
        // A corner on paving that names nothing has no piece within `near` and no soft one within
        // `soft`. Where that is a diagonal and the worn band's width or more, as at `GL0`, one such
        // corner keeps the outline and the band out of the whole square.
        let far_enough = naming.near > diagonal + SLACK_M
            && naming.soft > WORN_M + diagonal + 2.0 * SLACK_M;
        // An open square with a corner farther than its diagonal from every piece is not crossed,
        // and one on paving no corner of which names a piece has no worn band in it either.
        let idle = |k: usize| {
            let far = [names[k].1, names[k + width + 1].1];
            far[0].max(far[1]) > diagonal + SLACK_M
                && match ground(k) {
                    Ground::Open => true,
                    Ground::Paved => {
                        let [a, b] = [names[k + 1].1, names[k + width].1];
                        let nearest = far[0].min(far[1]).min(a).min(b);
                        let farthest = far[0].max(far[1]).max(a).max(b);
                        (if far_enough { farthest } else { nearest }) == f64::INFINITY
                    }
                    Ground::Mixed => false,
                }
        };
        // The squares whose centres lie between `low` and `high` on an axis, and at most one more
        // at each end: the lattice is even, and the distance decides.
        let half = 0.5 * step;
        let squares = |axis: &[f64], low: f64, high: f64| {
            let at = |v: f64| ((v - half - axis[1]) / step).max(0.0) as usize;
            1 + at(low)..(2 + at(high)).min(axis.len() - 2)
        };
        for (index, edge) in edges.iter().enumerate() {
            let bounds = edge.bounds();
            for j in squares(zs, bounds[1] - reach, bounds[3] + reach) {
                let z = zs[j] + half;
                let span = if edge.radius == 0.0 {
                    band_span(&[edge.a[0], edge.a[1], edge.b[0], edge.b[1]], reach, z)
                } else {
                    Some((bounds[0] - reach, bounds[2] + reach))
                };
                let Some((x0, x1)) = span else {
                    continue;
                };
                for i in squares(xs, x0, x1) {
                    let k = j * width + i;
                    if idle(k) {
                        continue;
                    }
                    let distance = edge.at(xs[i] + half, z).0.distance;
                    if distance > reach {
                        continue;
                    }
                    let [nearest, bare, soft] = &mut self.centres[k];
                    *nearest = nearest.min(distance);
                    if edge.is_bare() {
                        *bare = bare.min(distance);
                    }
                    if edge.is_soft() {
                        *soft = soft.min(distance);
                    }
                    self.pairs.push((k as u32, index as u32, distance));
                }
            }
        }
        // The pairs the square's own bound keeps, and the squares that need more than their names.
        self.needy.clear();
        self.needy.resize(width * height, false);
        let (centres, needy) = (&self.centres, &mut self.needy);
        self.pairs.retain(|&(square, piece, distance)| {
            let k = square as usize;
            let ground = ground(k);
            let [nearest, bare, soft] = centres[k];
            let crossed = match ground {
                Ground::Open => nearest <= 0.5 * diagonal,
                Ground::Paved => bare <= 0.5 * diagonal + SLACK_M,
                Ground::Mixed => true,
            };
            let beside_soft = (crossed || ground == Ground::Paved) && soft <= worn_reach;
            if !crossed && !beside_soft {
                return false;
            }
            let edge = &edges[piece as usize];
            let worn =
                edge.is_bare() && beside_soft && distance <= (bare + diagonal + SLACK_M).min(worn_reach);
            if distance > nearest + diagonal + SLACK_M && !worn {
                // Not needed, but whether a soft piece is near is asked again a quarter.
                return beside_soft && edge.is_soft() && distance <= worn_reach;
            }
            let named = [k, k + 1, k + width, k + width + 1].iter().any(|&c| names[c].0 == piece);
            needy[k] |= !named || (crossed && ground != Ground::Mixed);
            true
        });
        self.pairs.retain(|&(square, ..)| needy[square as usize]);
        self.pairs.sort_unstable_by_key(|&(square, piece, _)| (square, piece));
        self.last.clear();
        self.last.resize(width, (NO_SEAM, NO_SEAM));
        let pairs = std::mem::take(&mut self.pairs);
        for near in pairs.chunk_by(|a, b| a.0 == b.0) {
            let k = near[0].0 as usize;
            let (i, j) = (k % width, k / width);
            let area = [xs[i], zs[j], xs[i + 1], zs[j + 1]];
            self.candidates.clear();
            self.candidates.extend(near.iter().map(|&(_, piece, _)| (piece, false)));
            let ground = ground(k);
            let beside_soft = self.refine(edges, area);
            self.candidates.retain(|&(_, kept)| kept);
            let passes = |&&(piece, _): &&(u32, bool)| meets(&edges[piece as usize], area, -BESIDE_M);
            let through = match ground {
                Ground::Open => self.candidates.iter().find(passes),
                Ground::Paved => {
                    // A bare one on its side may have open ground within.
                    let bare = self.candidates.iter().find(|&&(piece, _)| {
                        let edge = &edges[piece as usize];
                        edge.is_bare() && meets(edge, area, BESIDE_M)
                    });
                    bare.filter(|_| {
                        self.candidates.iter().any(|c| passes(&c)) || open_between(edges, near, area)
                    })
                }
                Ground::Mixed => None,
            };
            let idle = match ground {
                Ground::Open => through.is_none(),
                Ground::Paved => through.is_none() && !beside_soft,
                Ground::Mixed => false,
            };
            if idle {
                continue;
            }
            let named = |piece: u32| {
                [k, k + 1, k + width, k + width + 1].iter().any(|&c| names[c].0 == piece)
            };
            self.list.clear();
            self.list.extend(self.candidates.iter().map(|c| c.0).filter(|&piece| !named(piece)));
            if self.list.is_empty() {
                // The corners name all it needs: a square whose classes agree still tells the
                // shader by its list that the outline passes through it.
                let Some(&(piece, _)) = through else {
                    continue;
                };
                self.list.push(piece);
            }
            self.push(k, width);
        }
        self.pairs = pairs;
    }

    // Marks the candidates of the square `area` some point of it may need, by the module's bound on
    // its quarters. Whether paving in it may lie within a worn band.
    fn refine(&mut self, edges: &[EdgePiece], area: [f64; 4]) -> bool {
        let mut beside_soft = false;
        for (x, z, diagonal) in quarters(area) {
            let (mut nearest, mut bare, mut soft) = (f64::INFINITY, f64::INFINITY, f64::INFINITY);
            self.distances.clear();
            for &(piece, _) in &self.candidates {
                let edge = &edges[piece as usize];
                let distance = edge.at(x, z).0.distance;
                self.distances.push(distance);
                nearest = nearest.min(distance);
                if edge.is_bare() {
                    bare = bare.min(distance);
                }
                if edge.is_soft() {
                    soft = soft.min(distance);
                }
            }
            let near = nearest + diagonal + SLACK_M;
            let within = WORN_M + 0.5 * diagonal + SLACK_M;
            let here = soft <= within;
            beside_soft |= here;
            let worn = if here {
                (bare + diagonal + SLACK_M).min(within)
            } else {
                0.0
            };
            for ((piece, kept), &distance) in self.candidates.iter_mut().zip(&self.distances) {
                *kept |= distance <= near || (distance <= worn && edges[*piece as usize].is_bare());
            }
        }
        beside_soft
    }

    // Gives the square of lower corner `k` the list in `self.list`: that of the square before it
    // in its row or column where equal.
    fn push(&mut self, k: usize, width: usize) {
        let (i, k) = (k % width, k as u32);
        let beside = [self.last[i - 1], self.last[i]].into_iter().zip([k - 1, k - width as u32]);
        let same = beside.filter(|((square, _), next)| square == next).map(|((_, start), _)| start);
        let same = same.into_iter().find(|&start| {
            let start = start as usize;
            self.lists[start] as usize == self.list.len()
                && self.lists[start + 1..start + 1 + self.list.len()] == self.list[..]
        });
        let start = same.unwrap_or_else(|| {
            let start = self.lists.len() as u32;
            self.lists.push(self.list.len() as u32);
            self.lists.extend_from_slice(&self.list);
            start
        });
        self.last[i] = (k, start);
        self.squares.push((k, start));
    }

    /// Marks every listed piece as named (`row_of[piece] = 0`), so the row compaction gives it its
    /// rows. `O(listed pieces)`.
    pub(super) fn mark_rows(&self, row_of: &mut [u32]) {
        let mut at = 0;
        while at < self.lists.len() {
            let count = self.lists[at] as usize;
            for &piece in &self.lists[at + 1..at + 1 + count] {
                row_of[piece as usize] = 0;
            }
            at += 1 + count;
        }
    }

    /// Joins the lists to the seams' in `texels` and `squares` (`extras.rs` `pack`): a square's
    /// list holds its seams' rows, then its pieces' numbers (`row_of`, after the compaction), and
    /// its first value counts `seams + 4096 x pieces`. The seams' own lists stay where they are; a
    /// joined one follows them, once for all squares that share both. `O(squares log squares +
    /// listed)`.
    pub(super) fn pack(
        &mut self,
        row_of: &[u32],
        texels: &mut Vec<[f32; 4]>,
        squares: &mut Vec<(u32, u32)>,
    ) {
        if self.squares.is_empty() {
            return;
        }
        self.joined.clear();
        self.joined.extend(self.squares.iter().map(|&(point, start)| {
            let seams = squares.binary_search_by_key(&point, |&(at, _)| at);
            (seams.map_or(NO_SEAM, |at| squares[at].1), start, point)
        }));
        self.joined.sort_unstable();
        self.merged.clear();
        for shared in self.joined.chunk_by(|a, b| (a.0, a.1) == (b.0, b.1)) {
            let (seams, start, _) = shared[0];
            let start = start as usize;
            let pieces = &self.lists[start + 1..start + 1 + self.lists[start] as usize];
            let first = texels.len();
            let seam_count =
                if seams == NO_SEAM { 0 } else { texels[seams as usize][0] as usize };
            let count = seam_count + pieces.len();
            texels.resize(first + (count + 1).div_ceil(4), [0.0; 4]);
            texels[first][0] = (seam_count as u32 + PIECE_COUNT * pieces.len() as u32) as f32;
            for k in 1..=seam_count {
                texels[first + k / 4][k % 4] = texels[seams as usize + k / 4][k % 4];
            }
            for (k, &piece) in (seam_count + 1..).zip(pieces) {
                texels[first + k / 4][k % 4] = row_of[piece as usize] as f32;
            }
            self.merged.extend(shared.iter().map(|&(.., point)| (point, first as u32)));
        }
        self.merged.sort_unstable();
        // The seams' squares without pieces keep their list.
        let merged = &self.merged;
        squares.retain(|(point, _)| merged.binary_search_by_key(point, |&(at, _)| at).is_err());
        squares.extend_from_slice(merged);
        squares.sort_unstable();
    }
}

// Whether a square with paving at its corners is open ground: its sides may lie on the paving's own
// (a grass strip one lattice step wide), whose points are the paving's. By the pieces of `near`
// nearest to its centre: a bare one with the centre beyond it.
fn open_between(edges: &[EdgePiece], near: &[(u32, u32, f64)], area: [f64; 4]) -> bool {
    let (x, z) = (0.5 * (area[0] + area[2]), 0.5 * (area[1] + area[3]));
    let nearest = near.iter().map(|near| near.2).fold(f64::INFINITY, f64::min);
    near.iter().any(|&(_, piece, distance)| {
        let edge = &edges[piece as usize];
        distance <= nearest + SLACK_M && edge.is_bare() && !edge.at(x, z).1
    })
}

// Whether the piece meets the square `area` grown by `by` on every side; an arc also where it
// passes a little beside it.
fn meets(edge: &EdgePiece, area: [f64; 4], by: f64) -> bool {
    if edge.radius == 0.0 {
        let [x0, z0, x1, z1] = area;
        return crosses([x0 - by, z0 - by, x1 + by, z1 + by], edge.a, edge.b);
    }
    quarters(area).any(|(x, z, diagonal)| edge.at(x, z).0.distance <= 0.5 * diagonal)
}

// The centres of a square's quarters, each with their diagonal.
fn quarters(area: [f64; 4]) -> impl Iterator<Item = (f64, f64, f64)> {
    let quarter = 0.25 * (area[2] - area[0]);
    (0..4).map(move |corner| {
        let x = area[0] + quarter * f64::from(1 + 2 * (corner & 1));
        let z = area[1] + quarter * f64::from(1 + (corner & 2));
        (x, z, 2.0 * quarter * std::f64::consts::SQRT_2)
    })
}

/// How many seams a list counts whose first value is `head`.
pub(super) fn seams_listed(head: f32) -> usize {
    (head as u32 % PIECE_COUNT) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_counts_all_a_slot_holds() {
        for level in [Level::Gl0, Level::Gl1, Level::Gl2, Level::Gl3 { step: 2 }] {
            let (seams, pieces) = (level.seam_capacity() as u32, level.edge_capacity() as u32);
            assert!(seams < PIECE_COUNT, "{level:?}: {seams} seams");
            let head = seams + PIECE_COUNT * pieces;
            assert_eq!(head as f32 as u32, head, "{level:?}: exact as f32");
            assert_eq!(seams_listed(head as f32) as u32, seams, "{level:?}");
        }
    }
}
