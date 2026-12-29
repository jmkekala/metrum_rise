// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `buildings` that other test modules use too.

use crate::nodes::sim::core::SimCore;
use crate::simulation::network::graph::Edge;
use crate::simulation::network::roadbed::RoadProfile;
use crate::simulation::zoning::ZoneType;
use godot::prelude::Vector2;

// The Kuopio buildability fixture's houses (2 x 2 cell lots, an entrance anchor), as the
// growth-path tests register them.
pub(in crate::nodes::sim::core::tests) fn register_houses(core: &mut SimCore) {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../benchmarks/fixtures/kuopio-terrain/residential-buildability.json"
    )))
    .unwrap();
    for asset in fixture["assets"].as_array().unwrap() {
        let mut manifest: crate::assets::AssetManifest =
            toml::from_str(asset.as_str().unwrap()).unwrap();
        for part in &mut manifest.mesh_parts {
            part.imported_bounds = Some([[-0.75, 0.0, -0.75], [0.75, 1.0, 0.75]]);
        }
        core.allocator
            .registry
            .register("fixture", manifest, String::new());
    }
}

// The frozen test pack's two-cell-deep houses (`house_1_left`, `house_1_right`, level 1, with
// their LOD0 bounds), for the Godot tests' fixtures, whose saves the game loads beside that pack
// (`TOOLS-57` TP2). Returns the left house's id.
pub(in crate::nodes::sim::core::tests) fn register_frozen_houses(core: &mut SimCore) -> String {
    let ids = crate::nodes::sim::core::street_scene::register_entries(
        core,
        crate::assets::test_pack::test_pack_entries(
            &[
                "kuopio-test:building.residential.house_1_left",
                "kuopio-test:building.residential.house_1_right",
            ],
            true,
        ),
    );
    ids[0].clone()
}

// Where a point lies across `edge`: its signed offset along the lanes' normal (positive right of
// the forward direction), and the edge's tangent there. The oracle side, independent of the
// building's own side code.
pub(super) fn lateral(edge: &Edge, point: Vector2) -> (f32, Vector2) {
    let (a, b) = (edge.physical_geometry[0], edge.physical_geometry[1]);
    let (a, b) = (Vector2::new(a.x, a.z), Vector2::new(b.x, b.z));
    let tangent = (b - a).normalized();
    let normal = Vector2::new(-tangent.y, tangent.x);
    ((point - a).dot(normal), tangent)
}

// The curb a frontage on the side of `point` reads, from the roadbed's own profile (the bands it
// builds): the carriageway's edge and the sidewalk's outer edge, from the centreline.
pub(super) fn curb(edge: &Edge, point: Vector2) -> (f32, f32) {
    let positive = lateral(edge, point).0 > 0.0;
    RoadProfile::for_edge(edge).side_half_widths_m(positive)
}

// Zones `edge`'s street side `sign` (+1 north, +z: the positive lateral side of a road running
// east) over `xs` (world x; the arms run west or east) with the low residential land use by one
// Street stroke through the game's line step (`SimCore::zone_stretch`, 6 m past the curb's
// sidewalk edge), then fills the zoned free land through growth's own execution
// (`street_scene::grow_full`, built at once). Returns the buildings grown that front `edge`, in
// growth order (`PARCEL-12` round p12-P1-5).
pub(in crate::nodes::sim::core::tests) fn grow(
    core: &mut SimCore,
    edge: usize,
    sign: f32,
    xs: [f32; 2],
) -> Vec<usize> {
    use crate::simulation::parcels::frontage::LineValue;
    use crate::simulation::parcels::land_use::LandUse;
    use crate::simulation::zoning::profiles::ZoneDensity;
    // the game's per-frame publication brings the book up to the roads the test laid
    core.adopt_book_and_seal_take();
    core.finalize_network_render_products();
    let road = core.region_graph.edge(edge).clone();
    let (_, outer) = curb(&road, Vector2::new(xs[0], sign * 10.0));
    let row = sign * (outer + 6.0);
    let mm = |v: f32| (f64::from(v) * 1000.0).round() as i64;
    let land_use = LandUse::of_zoning(ZoneType::Residential, ZoneDensity::Low).unwrap();
    let written = core.zone_stretch(
        [mm(xs[0]), mm(row)],
        [mm(xs[1]), mm(row)],
        LineValue::Land(land_use),
    );
    assert!(matches!(written, Some(Ok(_))), "a street side beside the curb: {written:?}");
    let before = core.allocator.buildings.len();
    crate::nodes::sim::core::street_scene::grow_full(core);
    (before..core.allocator.buildings.len())
        .filter(|&index| core.allocator.buildings[index].edge_idx == edge)
        .collect()
}
