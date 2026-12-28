// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `setback_ramps` that other test modules use too.

use crate::assets::test_pack::hillside_setback_entries;
use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::street_scene::register_entries;
use godot::prelude::Vector2;

// Registers the setback versions; returns their qualified ids.
pub(super) fn register_setback_kinds(core: &mut SimCore) -> Vec<String> {
    register_entries(core, hillside_setback_entries())
}

// [`register_setback_kinds`] with each version made an explicit asset (`make_explicit`,
// `PARCEL-12` round EX): a building on a parcel takes a generated plot, so the tests of a
// version's own authored setback, drive, walk and yard place it through the explicit tool,
// which keeps its site.
pub(super) fn register_explicit_setback_kinds(core: &mut SimCore) -> Vec<String> {
    let entries = hillside_setback_entries().map(|entries| {
        entries
            .into_iter()
            .map(|(pack, mut manifest, dir)| {
                crate::nodes::sim::core::street_scene::make_explicit(&mut manifest);
                (pack, manifest, dir)
            })
            .collect()
    });
    register_entries(core, entries)
}

// A point's distance from a polygon: 0 inside. O(corners).
pub(in crate::nodes::sim::core::tests) fn polygon_distance(p: Vector2, polygon: &[Vector2]) -> f32 {
    let n = polygon.len();
    let mut inside = false;
    let mut nearest = f32::INFINITY;
    for i in 0..n {
        let (a, b) = (polygon[i], polygon[(i + 1) % n]);
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
            inside = !inside;
        }
        let ab = b - a;
        let t = ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0);
        nearest = nearest.min(p.distance_to(a + ab * t));
    }
    if inside { 0.0 } else { nearest }
}
