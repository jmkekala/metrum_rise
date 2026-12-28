// SPDX-License-Identifier: GPL-3.0-or-later

//! Forest exclusion from occupied lots and the exposed road verge lattice.

use super::{SimCore, bedrock::cut};
use godot::prelude::Vector2;

const CLEAR_M: f32 = 1.5;
pub(super) const EDGE_M: f32 = 5.0;
pub(super) const RAMP_M: f32 = EDGE_M - CLEAR_M;
type Lot = [Vector2; 4];

// Same 8 m buckets as the rock and grass cuts, local to the requested square.
pub(super) struct Lots {
    low: Vector2,
    width: usize,
    cells: Vec<Vec<Lot>>,
}

impl Lots {
    pub(super) fn new(low: Vector2, span: f32, lots: &[Lot], pad: f32) -> Self {
        let width = (span / 8.0).ceil() as usize + 1;
        Self {
            low,
            width,
            cells: cut::padded_buckets(low, width, lots, pad),
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    pub(super) fn at(&self, p: Vector2) -> &[Lot] {
        let cell = (p - self.low) / 8.0;
        self.cells
            .get(cell.y as usize * self.width + cell.x as usize)
            .map_or(&[], Vec::as_slice)
    }

    pub(super) fn share(&self, p: Vector2) -> u8 {
        self.at(p)
            .iter()
            .map(|&lot| ramp(distance(lot, p) - CLEAR_M))
            .min()
            .unwrap_or(255)
    }
}

// Euclidean distance outside the occupied rectangle, including rounded corners.
fn distance([a, b, _, d]: Lot, p: Vector2) -> f32 {
    let excess = |axis: Vector2| {
        let len = axis.length();
        let projection = (p - a).dot(axis) / len;
        (-projection).max(projection - len).max(0.0)
    };
    Vector2::new(excess(b - a), excess(d - a)).length()
}

pub(super) fn ramp(outside: f32) -> u8 {
    let t = (outside / RAMP_M).clamp(0.0, 1.0);
    (255.0 * t * t * (3.0 - 2.0 * t)).round() as u8
}

// Gather once per lattice. Site cells index the support, which may be
// inset from the occupied rectangle by up to a site diameter.
pub(super) fn apply_lots(
    world: &SimCore,
    origin: Vector2,
    n: usize,
    step: f32,
    open: &mut [u8],
    margin: &mut [u8],
) {
    let a = &world.allocator;
    if a.building_sites.is_empty() {
        return;
    }
    let span = (n - 1) as f32 * step;
    let reach = EDGE_M + 2.0 * a.max_site_radius_m;
    let low = origin - Vector2::splat(reach);
    let high = origin + Vector2::splat(span + reach);
    let mut lots = Vec::new();
    a.site_cells.visit([low.x, low.y, high.x, high.y], |i| {
        lots.push(a.building_sites[i].lot_footprint_world);
    });
    if lots.is_empty() {
        return;
    }
    let mask = Lots::new(origin, span, &lots, EDGE_M);
    for (i, value) in margin.iter_mut().enumerate() {
        let p = origin + Vector2::new((i % n) as f32, (i / n) as f32) * step;
        let share = mask.share(p);
        *value = (*value).min(share);
        if share == 0 {
            open[i] = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_margin_is_continuous_across_bucket_and_chunk_edges() {
        let lot = [
            Vector2::new(0., -4.),
            Vector2::new(4., 0.),
            Vector2::new(0., 4.),
            Vector2::new(-4., 0.),
        ];
        let a = Lots::new(Vector2::splat(-8.), 32., &[lot], EDGE_M);
        let b = Lots::new(Vector2::new(6., -8.), 16., &[lot], EDGE_M);
        assert_eq!(a.share(Vector2::ZERO), 0);
        let row: Vec<_> = (5..=10)
            .map(|x| a.share(Vector2::new(x as f32, 0.)))
            .collect();
        assert_eq!(row[0], 0);
        assert_eq!(row[5], 255);
        assert!(row[..5].windows(2).all(|pair| pair[0] < pair[1]));
        for x in 6..=10 {
            let p = Vector2::new(x as f32, 0.);
            assert_eq!(a.share(p), b.share(p));
        }
    }
}
