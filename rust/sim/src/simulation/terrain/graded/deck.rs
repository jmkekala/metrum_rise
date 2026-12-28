// SPDX-License-Identifier: GPL-3.0-or-later

//! Bridge decks over the graded terrain (`TERRAIN-90`): a deck's outer chain bounds the ground
//! from above only, so the ground never reaches the deck of a low bridge.
//!
//! A deck seam is an outer-chain segment of a bridge deck (a bridge span, or a node piece where
//! only structures meet). It gives no lower bound, no coverage, no nearest seam and no discard:
//! it mirrors the retained seam of a tunnel's approach, which bounds from below only. Its bound
//! at a point `p` is
//!
//! - outside every deck, `U = min_s (h_s + k d_s)` over the deck seams within the cap, the cone's
//!   upper half;
//! - under a deck, also the inside rule continued under it: with `ρ` the lowest deck top triangle
//!   holding `p`, `I = max(ρ - k D_in, min(ρ, max_s (h_s - k d_s)))` over the deck seams nearer
//!   than `D_in`, the arm of the nearest edge (as the maximum over the seams' arms, so no nearest
//!   seam is searched), never above the deck and at least the deep rule's `ρ - k D_in`;
//!
//! and the graded value is the overlap rule over the base capped by it,
//! `g = max(L, min(b, U, I, U_roads))`: a road's lower bound still wins, and ground far below a
//! deck keeps its base. At the deck's edge `I` meets `U` at the seam height, so the ground ties
//! in to the deck edge at the slope ratio as at a grounded road's seam and lies in the hidden
//! trench under the deck.
//!
//! Exact pruning: only the deck seams within `max(D_in, (b_hi - h_lo) / k)` of the evaluated
//! points (`b_hi` the highest base there) and the deck triangles whose lowest corner minus
//! `k D_in` comes within the base are kept; every other seam's upper bound lies above the base
//! and its arm beyond `D_in`, and every other triangle's inside rule above the base, so the
//! capped base `min(b, U, I)` is bitwise the evaluation over every deck within the cap.

use super::coverage::{BoxedTriangle, triangle_box};
use super::grade::{CAP_M, INSIDE_REACH_M, TIE_IN_SLOPE, inside_deep, may_bind};
use super::prune::box_distance;
use super::seams::{Seam, road_seam};
use super::tile::{grown, meets};
use crate::simulation::network::roadbed::{CoverageTriangle, PieceId, RoadbedSystem};

// Window growth beyond the cap, as the road seams' gathers take it.
const WINDOW_PAD_M: f64 = 1.0;
// A deck triangle's box padding, as the coverage pads its triangles.
const PAD_M: f64 = 0.01;
// Slack on a deck triangle's height test: its interpolated `f32` height lies within rounding
// of its corners' range, so a larger slack only keeps more.
const HEIGHT_SLACK_M: f64 = 1.0e-3;

/// The decks one bake or query window reads: the deck seams and triangles that may cap a base
/// at its points, and whether any deck seam comes within the cap at all (the queries' tile
/// choice counts deck seams as it counts road seams). Reused between windows.
#[derive(Default)]
pub(super) struct DeckWindow {
    pub(super) ditches: super::ditch::Ditches,
    seams: Vec<Seam>,
    triangles: Vec<BoxedTriangle>,
    pieces: Vec<PieceId>,
    // The boxes of every deck seam within the cap and window pad of the rectangle, kept or not.
    near: Vec<[f64; 4]>,
    // The highest base at the window's points the decks were kept under.
    base_hi: f64,
}

impl DeckWindow {
    /// Gathers the decks that may cap the base at points of `rect` whose base is at most
    /// `base_hi()` (asked only where a deck piece comes near), from the deck pieces of `pieces`
    /// (their bounds within the cap of `rect`; `None` looks them up). Seams in key order, unique.
    /// `O(P + V / 8 + S log S + T)` for the deck pieces met, their chains and the `T` top
    /// triangles of their cells meeting `rect`.
    pub(super) fn gather(
        &mut self,
        roadbed: &RoadbedSystem,
        rect: [f64; 4],
        base_hi: impl FnOnce() -> f64,
        pieces: Option<&[PieceId]>,
    ) {
        let window = grown(rect, CAP_M + WINDOW_PAD_M);
        let pieces = match pieces {
            Some(pieces) => pieces,
            None => {
                roadbed.deck_pieces_in_bounds(window, &mut self.pieces);
                &self.pieces[..]
            }
        };
        let (seams, triangles) = (&mut self.seams, &mut self.triangles);
        seams.clear();
        triangles.clear();
        self.near.clear();
        if pieces.is_empty() {
            return;
        }
        let base_hi = base_hi();
        self.base_hi = base_hi;
        let near = &mut self.near;
        roadbed.for_each_deck_seam_from_pieces(window, pieces, |[a, b]| {
            let seam = road_seam(a, b);
            let distance = box_distance(seam.box_xz(), rect);
            if distance <= CAP_M + WINDOW_PAD_M {
                near.push(seam.box_xz());
            }
            if may_bind(
                seam.height_range(),
                (base_hi, base_hi),
                distance,
                INSIDE_REACH_M,
            ) {
                seams.push(seam);
            }
        });
        seams.sort_unstable_by_key(Seam::key);
        seams.dedup_by_key(|seam| seam.key());
        let cover = grown(rect, PAD_M);
        roadbed.for_each_deck_top_triangle_from_pieces(cover, pieces, |triangle| {
            let lowest = triangle.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
            let area = triangle_box(&triangle);
            if meets(area, cover)
                && lowest - TIE_IN_SLOPE * INSIDE_REACH_M <= base_hi + HEIGHT_SLACK_M
            {
                triangles.push((area, triangle));
            }
        });
    }

    /// Whether no deck may cap a base of the window.
    pub(super) fn is_empty(&self) -> bool {
        self.seams.is_empty() && self.triangles.is_empty() && self.ditches.is_empty()
    }

    /// Whether some deck seam comes within the cap and window pad of the window's rectangle,
    /// kept or not: a query tile with one is not quiet, as with a road seam.
    pub(super) fn near(&self) -> bool {
        !self.near.is_empty()
    }

    /// [`Self::near`] for `rect` instead, inside the window's rectangle grown by the cap.
    pub(super) fn near_to(&self, rect: [f64; 4]) -> bool {
        (self.near.iter()).any(|&area| box_distance(area, rect) <= CAP_M + WINDOW_PAD_M)
    }

    /// The tile inputs of the kept decks: the seams' keys in key order and the triangles' bits
    /// sorted and unique.
    pub(super) fn inputs(&self, seams: &mut Vec<[u64; 6]>, triangles: &mut Vec<[u64; 9]>) {
        seams.clear();
        seams.extend(self.seams.iter().map(Seam::key));
        triangles.clear();
        triangles.extend(self.triangles.iter().map(|(_, triangle)| {
            let [a, b, c] = triangle;
            [a.x, a.y, a.z, b.x, b.y, b.z, c.x, c.y, c.z].map(f64::to_bits)
        }));
        triangles.sort_unstable();
        triangles.dedup();
    }

    /// The deck bound at the world point `(x, z)`, `+inf` where no deck caps it: the base the
    /// overlap rule reads there is `min(b, bound)`. Over every kept seam and triangle, the one
    /// definition the raster below equals. `O(S + T)`.
    pub(super) fn bound_at(&self, x: f64, z: f64) -> f64 {
        let (mut upper, mut arms) = (f64::INFINITY, f64::NEG_INFINITY);
        for seam in &self.seams {
            add(seam, x, z, &mut upper, &mut arms);
        }
        let mut deck = f32::INFINITY;
        for (area, triangle) in &self.triangles {
            if x < area[0] || x > area[2] || z < area[1] || z > area[3] {
                continue;
            }
            if let Some(height) = RoadbedSystem::top_triangle_height_at(triangle, x, z) {
                deck = deck.min(height + 0.0);
            }
        }
        bound(upper, arms, deck).min(self.ditches.bound_at(x, z))
    }

    /// [`Self::bound_at`] at every point of the lattice `xs` x `zs` (sorted, row-major by `z`,
    /// inside the gathered rectangle) into `out`, `+inf` where no deck caps it; empty where no
    /// deck is kept. Each seam visits only the points within its reach (its box grown by
    /// `max(D_in, (b_hi - h_lo) / k)` for the gather's `b_hi`, where
    /// it can bind; a point outside has `h + k d` above its base and no arm), each triangle the
    /// points in its box (the roadbed's predicate, as the coverage raster): the same values
    /// bitwise. `O(S log N + T log N + points in the seams' reaches and triangles' boxes)`,
    /// allocation-free once the buffers are warm.
    pub(super) fn raster(
        &self,
        (xs, zs): (&[f64], &[f64]),
        (upper, arms, deck): (&mut Vec<f64>, &mut Vec<f64>, &mut Vec<f32>),
        out: &mut Vec<f64>,
    ) {
        out.clear();
        if self.is_empty() || xs.is_empty() || zs.is_empty() {
            return;
        }
        if self.seams.is_empty() && self.triangles.is_empty() {
            out.resize(xs.len() * zs.len(), f64::INFINITY);
            self.ditches.raster(xs, zs, out, deck);
            return;
        }
        let base_hi = self.base_hi;
        let count = xs.len() * zs.len();
        let width = xs.len();
        for (buffer, value) in [(&mut *upper, f64::INFINITY), (&mut *arms, f64::NEG_INFINITY)] {
            buffer.clear();
            buffer.resize(count, value);
        }
        deck.clear();
        deck.resize(count, f32::INFINITY);
        let span = |lines: &[f64], lo: f64, hi: f64| {
            lines.partition_point(|&v| v < lo)..lines.partition_point(|&v| v <= hi)
        };
        for seam in &self.seams {
            let (h_lo, h_hi) = seam.height_range();
            let reach = super::grade::bind_reach((h_lo, h_hi), (base_hi, base_hi))
                .max(super::grade::band_reach(INSIDE_REACH_M));
            let area = grown(seam.box_xz(), reach);
            for j in span(zs, area[1], area[3]) {
                for i in span(xs, area[0], area[2]) {
                    let k = j * width + i;
                    add(seam, xs[i], zs[j], &mut upper[k], &mut arms[k]);
                }
            }
        }
        for (area, triangle) in &self.triangles {
            let Some(prepared) = CoverageTriangle::new(triangle) else {
                continue;
            };
            let columns = span(xs, area[0], area[2]);
            if columns.is_empty() {
                continue;
            }
            for j in span(zs, area[1], area[3]) {
                let row = &mut deck[j * width + columns.start..j * width + columns.end];
                prepared.for_each_held_in_row(&xs[columns.clone()], zs[j], |i, height| {
                    row[i] = row[i].min(height + 0.0);
                });
            }
        }
        out.extend(
            (upper.iter().zip(arms.iter()).zip(deck.iter()))
                .map(|((&upper, &arms), &deck)| bound(upper, arms, deck)),
        );
        self.ditches.raster(xs, zs, out, deck);
    }
}

// Adds one deck seam's cone at `(x, z)`: its upper bound within the cap, its arm within `D_in`.
fn add(seam: &Seam, x: f64, z: f64, upper: &mut f64, arms: &mut f64) {
    let at = seam.at(x, z);
    if at.distance <= CAP_M {
        *upper = upper.min(at.height + TIE_IN_SLOPE * at.distance);
    }
    if at.distance < INSIDE_REACH_M {
        *arms = arms.max(at.height - TIE_IN_SLOPE * at.distance);
    }
}

// The bound from the seams' upper bound `upper`, their arms `arms` (`-inf` without one) and the
// lowest deck over the point (`+inf` without one).
fn bound(upper: f64, arms: f64, deck: f32) -> f64 {
    if deck == f32::INFINITY {
        return upper;
    }
    let deck = f64::from(deck);
    upper.min(inside_deep(deck).max(arms.min(deck)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bound_ties_in_at_the_edge_and_stays_under_the_deck() {
        // A deck edge along x at height 10, the deck on its left (z > 0) at height 10.
        let deck = DeckWindow {
            seams: vec![Seam {
                a: [-50.0, 10.0, 0.0],
                b: [50.0, 10.0, 0.0],
                kind: super::super::seams::SeamKind::Road,
                retained: false,
            }],
            ..DeckWindow::default()
        };
        // Outside: the cone's upper half.
        assert_eq!(bound(10.0 + 0.5 * 3.0, f64::NEG_INFINITY, f32::INFINITY), 11.5);
        assert_eq!(deck.bound_at(0.0, -3.0), 11.5);
        // Under the deck: the arm, then the deep rule, never above the deck.
        assert_eq!(bound(10.5, 9.5, 10.0), 9.5);
        assert_eq!(bound(20.0, f64::NEG_INFINITY, 10.0), 9.0);
        assert_eq!(bound(20.0, 12.0, 10.0), 10.0);
    }

    // `TERRAIN-90`: a level bridge deck lying on cross-sloped ground whose base stands above it
    // (the user's entrance road, edge 4): at every `GL0` lattice point under the deck the graded
    // ground lies under it by the inside rule's drop, `deck - k min(sigma, D_in)` for its distance
    // `sigma` from the nearest deck seam; the ground beside it ties in under `h + k d`; the bake
    // equals the queries bitwise; the pruned bake equals the unpruned one at any worker count,
    // batch and order.
    #[test]
    fn a_low_deck_keeps_the_ground_under_it() {
        use super::super::coverage::covered_height_at;
        use super::super::graded_sites::NoSites;
        use super::super::site_fixtures::structure_mouth;
        use super::super::fixtures::{assert_exact_pruning, bake_with, compiled, terrain};
        use super::super::tile::{Evaluation, Level, TileKey, lattice};
        use super::super::{GradedSurface, QueryScratch};
        use crate::simulation::network::types::EdgeClass;
        // A road level at 0 along x, a bridge from x = 0 to 90; the base rises across it at 6 %,
        // 0.15 m above the deck on its centreline and 0.57 m at its north edge.
        let (graph, _) = structure_mouth(EdgeClass::Bridge, 0.0);
        let terrain = terrain(|_, z| 0.15 + 0.06 * z);
        let roadbed = compiled(&graph);
        let tiles: Vec<TileKey> = [0, 1]
            .into_iter()
            .flat_map(|x| [-1, 0].map(|z| TileKey { x, z }))
            .collect();
        let payloads = bake_with(&terrain, &roadbed, &NoSites, &tiles, Level::Gl0, Evaluation::Lanes);
        let surface = GradedSurface {
            terrain: &terrain,
            roadbed: &roadbed,
            sites: &NoSites,
            query_index: None,
        };
        let mut deck_seams = Vec::new();
        let mut pieces = Vec::new();
        let world = [-300.0, -300.0, 300.0, 300.0];
        roadbed.deck_pieces_in_bounds(world, &mut pieces);
        roadbed.for_each_deck_seam_from_pieces(world, &pieces, |[a, b]| {
            deck_seams.push(road_seam(a, b))
        });
        assert!(!deck_seams.is_empty(), "the bridge publishes deck seams");
        let (mut scratch, mut grounded) = (QueryScratch::default(), Vec::new());
        let (mut xs, mut zs) = (Vec::new(), Vec::new());
        let (mut under, mut above_before, mut beside) = (0, 0, 0);
        for payload in &payloads {
            lattice(&terrain, payload.tile, Level::Gl0, &mut xs, &mut zs);
            for (j, &z) in zs.iter().enumerate() {
                for (i, &x) in xs.iter().enumerate() {
                    let base = surface.base_height_at(x, z, &mut scratch);
                    let drawn = base + f64::from(payload.texels[j * xs.len() + i][0]);
                    if covered_height_at(&roadbed, x, z, &mut grounded).is_some() {
                        continue;
                    }
                    // The bake is the query's surface, bitwise.
                    let query = surface.ground_height_at(x, z, &mut scratch);
                    assert_eq!(drawn.to_bits(), query.to_bits(), "({x}, {z})");
                    let sigma = (deck_seams.iter())
                        .map(|seam| seam.at(x, z).distance)
                        .fold(f64::INFINITY, f64::min);
                    match roadbed.exposed_height_at(x as f32, z as f32) {
                        Some(deck) => {
                            under += 1;
                            above_before += usize::from(base > f64::from(deck));
                            // Never above the deck; past the approach's cones (whose lower
                            // bounds win near the mouth at x = 0) under it by the inside rule.
                            let deck = f64::from(deck);
                            assert!(drawn <= deck, "({x}, {z}): {drawn} over the deck {deck}");
                            let limit = deck - TIE_IN_SLOPE * sigma.min(INSIDE_REACH_M) + 1.0e-4;
                            assert!(x < 8.0 || drawn <= limit, "({x}, {z}): {drawn} over {limit}");
                        }
                        None if sigma < 3.0 => {
                            beside += 1;
                            let edge = (deck_seams.iter())
                                .map(|seam| {
                                    let at = seam.at(x, z);
                                    at.height + TIE_IN_SLOPE * at.distance
                                })
                                .fold(f64::INFINITY, f64::min);
                            assert!(drawn <= edge + 1.0e-4, "({x}, {z}): {drawn} over {edge}");
                        }
                        None => {}
                    }
                }
            }
        }
        assert!(under > 1000 && above_before > 1000 && beside > 100, "{under} {above_before} {beside}");
        assert_exact_pruning(&terrain, &roadbed, &NoSites, &tiles, &tiles, "low_deck");
    }

    // A high bridge leaves the ground as it was (`TERRAIN-90`): over the `TERRAIN-07-C`/`D`
    // valley bridge (the mouth fixture whose abutment and mouth rows the structure tests
    // measure), no deck bound lies below the base at any point a `GL0` or `GL1` bake evaluates,
    // so `min(b, D)` is the base and every value is the one before decks were read, bitwise.
    #[test]
    fn a_high_bridge_leaves_the_ground_as_it_was() {
        use super::super::sample::BaseWindow;
        use super::super::site_fixtures::structure_mouth;
        use super::super::fixtures::{compiled, window_tiles};
        use super::super::tile::{Level, lattice};
        use crate::simulation::network::types::EdgeClass;
        let (graph, terrain) = structure_mouth(EdgeClass::Bridge, -0.5);
        let roadbed = compiled(&graph);
        let (mut xs, mut zs, mut base) = (Vec::new(), Vec::new(), BaseWindow::default());
        let mut decks = DeckWindow::default();
        let mut tested = 0;
        for level in [Level::Gl0, Level::Gl1] {
            for tile in window_tiles() {
                lattice(&terrain, tile, level, &mut xs, &mut zs);
                let points = grown([xs[0], zs[0], xs[xs.len() - 1], zs[zs.len() - 1]], 0.5);
                base.fill(&terrain, grown(points, CAP_M + 2.0));
                decks.gather(&roadbed, points, || base.range(points).1, None);
                for &z in &zs {
                    for &x in &xs {
                        let (b, bound) = (base.at(x, z), decks.bound_at(x, z));
                        assert!(bound >= b, "{level:?} ({x}, {z}): bound {bound} under {b}");
                        tested += usize::from(bound.is_finite());
                    }
                }
            }
        }
        assert!(tested > 1000, "{tested} points near the deck");
    }
}
