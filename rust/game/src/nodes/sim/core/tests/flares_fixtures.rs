// SPDX-License-Identifier: GPL-3.0-or-later

//! The flares a building's drawn paving meets its road with (`RENDER-108`), read from the rings.

use godot::prelude::Vector2;

use super::*;

// The fill between a paving's side, the road's outer seam and the arc that joins them.
pub(super) struct Flare {
    pub(super) building: usize,
    pub(super) corner: Vector2,
    // the arc's ends on the paving's side and on the seam
    pub(super) on_side: Vector2,
    pub(super) on_seam: Vector2,
    centre: Vector2,
    radius: f32,
}

impl Flare {
    // Points of it, `n` steps a leg, its arc and its corner among them.
    pub(super) fn points(&self, n: usize) -> Vec<Vector2> {
        let share = |k: usize| k as f32 / n as f32;
        (0..=n)
            .flat_map(|i| (0..=n - i).map(move |j| (share(i), share(j))))
            .map(|(s, t)| {
                self.corner + (self.on_side - self.corner) * s + (self.on_seam - self.corner) * t
            })
            .filter(|p| p.distance_to(self.centre) >= self.radius - 1.0e-3)
            .collect()
    }

    // The unit direction from the paving's side to the road.
    pub(super) fn to_road(&self) -> Vector2 {
        (self.corner - self.on_side).normalized()
    }
}

// The flares of building `b`: the inward arcs beside a flare's foot, the short side that goes 2 cm
// under the road. Each lies at the road and inside the bounds the graded terrain finds the site by.
pub(super) fn flares_of(core: &SimCore, b: usize) -> Vec<Flare> {
    let on_road = |p: Vector2| {
        let roadbed = &core.transit_network.roadbed;
        roadbed.grounded_height_at(p.x, p.y).is_some()
    };
    let mut out = Vec::new();
    let bounds = core.allocator.site_change(b).unwrap().bounds;
    let outline = &core.allocator.building_sites[b].outline;
    for ring in outline.iter().flat_map(|rings| rings.iter()) {
        let n = ring.points.len();
        for i in (0..n).filter(|&i| ring.radii[i] < 0.0) {
            let [before, a, end, after] = [n - 1, 0, 1, 2].map(|k| ring.points[(i + k) % n]);
            let foot = |p: Vector2, next: Vector2| p.distance_to(next) < 0.025;
            let [on_side, on_seam] = match (foot(a, before), foot(end, after)) {
                (true, _) => [end, a],
                (_, true) => [a, end],
                _ => continue,
            };
            let centre = ring.centre(i).unwrap().map(|v| v as f32);
            let (centre, radius) = (Vector2::new(centre[0], centre[1]), ring.radii[i].abs());
            let middle = (a + end) * 0.5 - centre;
            let corner = centre + middle * (radius * radius / middle.length_squared());
            let flare = Flare { building: b, corner, on_side, on_seam, centre, radius };
            for at in [corner, on_seam] {
                assert!(on_road(at + flare.to_road() * 0.05), "a flare of {b} at {at:?} off the road");
            }
            for p in flare.points(4) {
                let within =
                    p.x >= bounds[0] && p.y >= bounds[1] && p.x <= bounds[2] && p.y <= bounds[3];
                assert!(within, "a flare of {b} at {p:?} outside {bounds:?}");
            }
            out.push(flare);
        }
    }
    out
}
