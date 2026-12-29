// SPDX-License-Identifier: GPL-3.0-or-later

//! `footprint PART mesh` (`BUILD-06` F3, "propose from mesh"): an outer wall ring proposed from
//! the model's `LOD0` alone, for a model without a facts sidecar. The ground band (the slice
//! between [`super::SLICE_M`] above the model's ground, as the ground-solid note reads it) is
//! sampled onto a grid of [`CELL_M`] cells inside the part's box; the cells are closed by
//! [`CLOSE_M`] (a door, open at ground level, is a gap in the band) and filled; the largest piece's
//! outline is traced along the cells' edges and simplified to at most
//! [`FOOTPRINT_MAX_POINTS`](crate::assets::asset::walls::FOOTPRINT_MAX_POINTS) points. Integer
//! grid work in a fixed order, so the same model gives the same ring. It is a proposal for the
//! author's eye: the band holds steps, plinths and low yard walls too, and closing fills notches
//! narrower than twice [`CLOSE_M`] and cuts each inside corner on an arc of that radius. Authoring only: O(triangles + samples + cells × closing disc).

use crate::assets::asset::geometry::{is_valid, signed_area};
use crate::assets::asset::walls::FOOTPRINT_MAX_POINTS;
use crate::assets::outline::{Grid, simplify};
use std::path::Path;

/// The grid's cell, metres.
const CELL_M: f32 = 0.25;
/// The closing radius, metres: gaps in the band narrower than twice this (doors) close.
const CLOSE_M: f32 = 1.25;
// Samples along each sliced edge, metres.
const SAMPLE_M: f32 = 0.1;
// The simplification tolerances tried in turn, metres, from just over a cell (the traced
// staircase of a slanted wall goes): the first giving a valid ring of at most the manifest's
// points wins.
const TOLERANCES_M: [f32; 4] = [0.3, 0.5, 0.8, 1.2];

/// The ring proposed for the model at `path` with part-local `bounds` (six floats), wound
/// positively, inside the bounds.
pub(super) fn mesh_ring(path: &Path, bounds: &[f32]) -> Result<Vec<[f32; 2]>, String> {
    let band = [bounds[1] + super::SLICE_M[0], bounds[1] + super::SLICE_M[1]];
    let radius = (CLOSE_M / CELL_M).round() as i32;
    let pad = radius + 2;
    let grid = Grid {
        nx: ((bounds[3] - bounds[0]) / CELL_M).ceil() as i32 + 2 * pad,
        nz: ((bounds[5] - bounds[2]) / CELL_M).ceil() as i32 + 2 * pad,
        origin: [bounds[0] - pad as f32 * CELL_M, bounds[2] - pad as f32 * CELL_M],
    };
    let mut wall = vec![false; grid.cells()];
    let mut slice = Vec::new();
    for triangle in &crate::assets::authoring::glb_bounds::glb_triangles(path)? {
        super::clip_to_band(triangle, band, &mut slice);
        for i in 0..slice.len() {
            let (a, b) = (slice[i], slice[(i + 1) % slice.len()]);
            let steps = ((b[0] - a[0]).hypot(b[1] - a[1]) / SAMPLE_M).ceil().max(1.0) as usize;
            for k in 0..=steps {
                let t = k as f32 / steps as f32;
                let p = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
                if p[0] < bounds[0] || p[0] > bounds[3] || p[1] < bounds[2] || p[1] > bounds[5] {
                    continue;
                }
                let x = ((p[0] - grid.origin[0]) / CELL_M).floor() as i32;
                let z = ((p[1] - grid.origin[1]) / CELL_M).floor() as i32;
                if let Some(i) = grid.at(x, z) {
                    wall[i] = true;
                }
            }
        }
    }
    if !wall.contains(&true) {
        return Err(format!(
            "{} has nothing {}-{} m above its ground inside the part's box",
            path.display(),
            super::SLICE_M[0],
            super::SLICE_M[1]
        ));
    }
    // Closing: grown by the disc, the outside found, grown back; what the outside does not reach
    // is the solid, filled.
    let offsets: Vec<(i32, i32)> = (-radius..=radius)
        .flat_map(|dz| (-radius..=radius).map(move |dx| (dx, dz)))
        .filter(|&(dx, dz)| dx * dx + dz * dz <= radius * radius)
        .collect();
    let grown = grid.dilate(&wall, &offsets);
    let open: Vec<bool> = grown.iter().map(|g| !g).collect();
    let outside = grid.flood(&open, [(0, 0)]);
    let solid: Vec<bool> = grid.dilate(&outside, &offsets).iter().map(|o| !o).collect();
    let piece = largest_piece(&grid, &solid);
    let outline = trace(&grid, &piece).ok_or("the ground band gives no closed outline")?;
    let to_metres = |(x, z): (i32, i32)| {
        [
            (grid.origin[0] + x as f32 * CELL_M).clamp(bounds[0], bounds[3]),
            (grid.origin[1] + z as f32 * CELL_M).clamp(bounds[2], bounds[5]),
        ]
    };
    let ring: Vec<[f32; 2]> = outline.into_iter().map(to_metres).collect();
    TOLERANCES_M
        .iter()
        .map(|&tolerance| simplify(&ring, tolerance))
        .find(|ring| {
            (3..=FOOTPRINT_MAX_POINTS).contains(&ring.len())
                && is_valid(ring)
                && signed_area(ring) > 0.0
        })
        .ok_or_else(|| "the traced outline does not simplify to a simple ring".to_owned())
}

// The largest four-connected piece of `solid`; ties go to the first in grid order.
fn largest_piece(grid: &Grid, solid: &[bool]) -> Vec<bool> {
    let mut taken = vec![false; solid.len()];
    let mut best: Option<Vec<bool>> = None;
    let mut best_count = 0;
    for z in 0..grid.nz {
        for x in 0..grid.nx {
            let i = (z * grid.nx + x) as usize;
            if !solid[i] || taken[i] {
                continue;
            }
            let piece = grid.flood(solid, [(x, z)]);
            let count = piece.iter().filter(|&&c| c).count();
            for (t, &p) in taken.iter_mut().zip(&piece) {
                *t |= p;
            }
            if count > best_count {
                best_count = count;
                best = Some(piece);
            }
        }
    }
    best.unwrap_or_else(|| vec![false; solid.len()])
}

// The outline of the cells `piece` along their edges, as grid corners wound positively (the
// piece on the left), collinear corners dropped; the loop of largest area when a corner where
// two cells only touch splits it. `None` for an empty piece.
fn trace(grid: &Grid, piece: &[bool]) -> Option<Vec<(i32, i32)>> {
    let loops = grid.loops(piece);
    let area = |ring: &Vec<(i32, i32)>| -> i64 {
        (0..ring.len())
            .map(|i| {
                let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
                i64::from(a.0) * i64::from(b.1) - i64::from(b.0) * i64::from(a.1)
            })
            .sum()
    };
    let ring = loops.into_iter().max_by_key(area)?;
    // Drop corners where the outline runs straight on.
    let n = ring.len();
    let kept: Vec<(i32, i32)> = (0..n)
        .filter(|&i| {
            let (p, c, q) = (ring[(i + n - 1) % n], ring[i], ring[(i + 1) % n]);
            (c.0 - p.0) * (q.1 - c.1) != (c.1 - p.1) * (q.0 - c.0)
        })
        .map(|i| ring[i])
        .collect();
    (kept.len() >= 3).then_some(kept)
}
