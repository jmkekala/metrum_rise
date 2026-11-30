// SPDX-License-Identifier: GPL-3.0-or-later

//! The full comparison (`TERRAIN-78` round R4, test builds): every indexed point query of a
//! fixture against the index-free reference, bitwise, where the sampled check beside each query
//! (`debug_reference`) compares one point in 256. The indexed queries share one scratch, as a
//! vehicle's or a walker's do, so a preparation's later passes (the lift's sites, the quiet
//! test's and the raycast's full gathers) run after its first pass. The fixtures are the
//! building sites' tests: ramps on slopes, corner lots and a cut.

use super::query::{GradedSurface, QueryScratch};
use std::fmt::Debug;

/// What a full comparison read: the queries compared, and the indexed scratch's counters (the
/// points the second pass lifted, its lift gathers and the sites they added to the first
/// pass's, and the full gathers).
// The fixtures assert some counters and report all of them.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FullComparison {
    pub(crate) queries: usize,
    pub(crate) lifts: u32,
    pub(crate) lift_gathers: u32,
    pub(crate) lift_sites: u32,
    pub(crate) full_gathers: u32,
}

// A vehicle's contacts about a point: one gather within 2.5 m, every contact its own query.
const CONTACTS: [[f64; 2]; 4] = [[0.0, 0.0], [2.5, -2.5], [-2.4, 1.3], [0.7, 2.5]];

fn bits<const N: usize>(values: [f64; N]) -> [u64; N] {
    values.map(f64::to_bits)
}

/// Compares at each of `points` every point query of the indexed `surface` (its query index
/// must be ready) with the same query of the index-free reference over the same inputs,
/// bitwise, panicking at the first difference. `label` names the fixture.
pub(crate) fn compare_every_query(
    surface: &GradedSurface<'_>,
    points: impl IntoIterator<Item = [f64; 2]>,
    label: &str,
) -> FullComparison {
    let index = surface.query_index.expect("an indexed surface");
    let reference = GradedSurface {
        query_index: None,
        ..*surface
    };
    let (mut indexed, mut fresh) = (QueryScratch::default(), QueryScratch::default());
    let mut queries = 0;
    let mut same = |what: &str, at: [f64; 2], answer: &dyn Debug, expected: &dyn Debug| {
        // Debug output of the bits and classes compares them exactly.
        let (answer, expected) = (format!("{answer:?}"), format!("{expected:?}"));
        assert_eq!(answer, expected, "{label}: {what} at {at:?}");
        queries += 1;
    };
    for at @ [x, z] in points {
        assert!(
            index.ready_for([x, z, x, z]),
            "{label}: the index answers {at:?}"
        );
        same(
            "ground",
            at,
            &bits([surface.ground_height_at(x, z, &mut indexed)]),
            &bits([reference.ground_height_at(x, z, &mut fresh)]),
        );
        same(
            "surface",
            at,
            &bits([surface.surface_height_at(x, z, &mut indexed)]),
            &bits([reference.surface_height_at(x, z, &mut fresh)]),
        );
        same(
            "mask",
            at,
            &surface.mask_at(x, z, &mut indexed),
            &reference.mask_at(x, z, &mut fresh),
        );
        same(
            "normal",
            at,
            &bits(surface.normal_at(x, z, &mut indexed)),
            &bits(reference.normal_at(x, z, &mut fresh)),
        );
        let pose = |(height, [a, b, c]): (f64, [f64; 3])| bits([height, a, b, c]);
        same(
            "surface pose",
            at,
            &pose(surface.surface_height_and_normal_at(x, z, &mut indexed)),
            &pose(reference.surface_height_and_normal_at(x, z, &mut fresh)),
        );
        surface.gather_near(x, z, 2.5, &mut indexed);
        for [dx, dz] in CONTACTS {
            let contact @ [cx, cz] = [x + dx, z + dz];
            same(
                "ground near",
                contact,
                &bits([surface.ground_height_near(cx, cz, &mut indexed)]),
                &bits([reference.ground_height_at(cx, cz, &mut fresh)]),
            );
            same(
                "surface near",
                contact,
                &bits([surface.surface_height_near(cx, cz, &mut indexed)]),
                &bits([reference.surface_height_at(cx, cz, &mut fresh)]),
            );
            same(
                "mask near",
                contact,
                &surface.mask_near(cx, cz, &mut indexed),
                &reference.mask_at(cx, cz, &mut fresh),
            );
        }
        // A camera's ray, slanted down onto the point from 60 m above its base.
        let origin = [
            x - 20.0,
            reference.base_height_at(x, z, &mut fresh) + 60.0,
            z - 10.0,
        ];
        let direction = [20.0, -60.0, 10.0];
        same(
            "raycast",
            at,
            &surface
                .raycast_surface(origin, direction, &mut indexed)
                .map(bits),
            &reference
                .raycast_surface(origin, direction, &mut fresh)
                .map(bits),
        );
    }
    let [lift_gathers, lift_sites, full_gathers] = indexed.site_gathers.get();
    FullComparison {
        queries,
        lifts: indexed.lifts.get(),
        lift_gathers,
        lift_sites,
        full_gathers,
    }
}
