// SPDX-License-Identifier: GPL-3.0-or-later

//! The flares of a grown block's drives and walks (`RENDER-108`), on straight streets, on a turning
//! circle's rim, on gravel and on a slope: no hedge stands in one, and none reaches another lot's.

use super::*;
use crate::nodes::sim::core::tests::flares_fixtures::{Flare, flares_of};

// Half the hedge's body, metres.
const HEDGE_HALF_M: f32 = 0.3;

fn distance_to_row(p: Vector2, from: Vector2, to: Vector2) -> f32 {
    let along = to - from;
    let t = ((p - from).dot(along) / along.length_squared()).clamp(0.0, 1.0);
    p.distance_to(from + along * t)
}

#[test]
fn a_grown_blocks_flares_stand_clear_of_its_hedges_and_of_each_other() {
    for (road, slope) in [(STREET_2L, 0.0), (GRAVEL, 0.0), (STREET_2L, 0.06)] {
        let (core, _) = grown_circle(road, 24.0, Vector2::new(slope, slope * 0.5));
        let houses = core.allocator.buildings.len();
        let flares: Vec<Flare> = (0..houses).flat_map(|b| flares_of(&core, b)).collect();
        let rows: Vec<_> = (0..houses)
            .filter_map(|b| border_rows(&core, core.allocator.yard_key(b)?))
            .flatten()
            .collect();
        let mut nearest = f32::MAX;
        for flare in &flares {
            for p in flare.points(8) {
                for row in &rows {
                    nearest = nearest.min(distance_to_row(p, row.from, row.to) - HEDGE_HALF_M);
                }
            }
        }
        println!(
            "{road} {slope}: {houses} houses, {} flares, {} rows, the nearest {nearest:.3} m",
            flares.len(),
            rows.len()
        );
        assert!(
            houses >= 10 && flares.len() >= 2 * houses,
            "{houses} houses, {} flares",
            flares.len()
        );
        assert!(
            !rows.is_empty() && nearest > 0.0,
            "a hedge {nearest} m from a flare"
        );
        for flare in &flares {
            for p in flare.points(8) {
                let other = (0..houses).filter(|&b| b != flare.building).find(|&b| {
                    let surfaces = &core.allocator.building_sites[b].surfaces;
                    surfaces
                        .iter()
                        .any(|s| polygon_distance(p, &s.vertices_world) < 1.0e-3)
                });
                assert_eq!(
                    other, None,
                    "a flare of {} on another's paving at {p:?}",
                    flare.building
                );
            }
        }
    }
}
