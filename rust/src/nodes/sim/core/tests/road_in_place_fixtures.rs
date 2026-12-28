// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `road_in_place` that other test modules use too.

use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::tests::road_crosswalks_fixtures::products;
use crate::simulation::network::graph::RoadMedian;
use crate::simulation::network::road_types::RoadAttributes;
use godot::prelude::Vector2;

// The in-place edit's verdict and its commit on the full spec: `""` when applied, else the
// refusal's reason. The preview must give the same verdict, and a refusal must change nothing.
pub(super) fn edit(
    core: &mut SimCore,
    edge: usize,
    (fwd, bkw, median): (u8, u8, Option<RoadMedian>),
    attributes: RoadAttributes,
) -> String {
    let before = (products(core), core.undo_stack.len());
    let preview = core
        .preview_edge_cross_section_internal(
            edge as i32,
            fwd,
            bkw,
            median,
            Default::default(),
            attributes,
        )
        .err()
        .map(|refusal| refusal.reason)
        .unwrap_or_default();
    assert_eq!(products(core), before.0, "a preview changes nothing");
    let applied =
        core.set_edge_cross_section_internal(edge as i32, fwd, bkw, median, Default::default(), attributes);
    assert_eq!(
        applied,
        preview.is_empty(),
        "the preview is the commit: {preview}"
    );
    if !applied {
        assert_eq!((products(core), core.undo_stack.len()), before, "{preview}");
    }
    preview
}

// A one-household house on a built parcel fronting `edge` at `(x, z)` (`PARCEL-12` round
// p12-P1-5): one station's Street stroke of the low residential land use on the side holding the
// point and the house on the free parcel holding it, built, with sites and entrances current
// (`street_scene::built_house_at`). Returns the building's index and its built parcel's id. Its
// cell lot's body went with its last test (round p12-P1-LO).
pub(super) fn house_fronting(
    core: &mut SimCore,
    edge: usize,
    (x, z): (f32, f32),
) -> (usize, u64) {
    let asset = register_one_household_house(core, "parcel_house", true);
    crate::nodes::sim::core::street_scene::built_house_at(core, &asset, edge, Vector2::new(x, z))
}

// The one-cell, one-household test house as `test:{name}`, registered once; with `boxed` a 6 m x
// 8 m structure box behind its door, without which no recipe makes its plot (rounds p12-P1-2 and
// p12-P1-3).
fn register_one_household_house(core: &mut SimCore, name: &str, boxed: bool) -> String {
    use crate::assets::AssetManifest;
    let id = format!("test:{name}");
    if core.allocator.registry.get(&id).is_none() {
        let mut manifest: AssetManifest = serde_json::from_value(serde_json::json!({
            "asset_id": name, "display_name": "House",
            "building": {
                "placement_mode": "zoned_private", "zone_type": "residential", "density": "low",
                "lot_width_cells": 1, "lot_depth_cells": 1,
                "flat_size_m2": 80.0, "household_capacity": 1
            },
            "mesh_parts": [{"name": "main", "lods": [{"file": "lod0.glb", "distance_min_m": 0.0}]}],
            "anchors": [{"type": "entrance", "name": "main", "position": [0.0, 0.0, 0.5], "forward": [0.0, 0.0, 1.0]}]
        }))
        .unwrap();
        manifest.validate().unwrap();
        if boxed {
            manifest.mesh_parts[0].imported_bounds = Some([[-3.0, 0.0, -7.5], [3.0, 6.0, 0.5]]);
        }
        core.allocator.registry.register("test", manifest, String::new());
    }
    id
}

// A hand-made built parcel of the parcel book (`PARCEL-10`, as round W2's tests make them), the
// square of side `size` metres from `x0` to `x1` and `z0` up, with no building: what a road edit
// takes is judged on the book's built parcels alone.
pub(super) fn add_built_square(core: &mut SimCore, (x0, x1): (f32, f32), z0: f32, size: f32) -> u64 {
    use crate::simulation::parcels::book::BuiltRecord;
    use crate::simulation::parcels::land_use::LandUse;
    let mm = |m: f32| (f64::from(m) * 1000.0).round() as i64;
    let (x0, x1) = (x0.min(x1), x0.max(x1));
    // counter-clockwise from the smallest vertex
    let polygon = vec![
        [mm(x0), mm(z0)],
        [mm(x1), mm(z0)],
        [mm(x1), mm(z0 + size)],
        [mm(x0), mm(z0 + size)],
    ];
    core.adopt_parcel_book();
    core.parcels.add_built(BuiltRecord {
        polygon,
        land_use: LandUse::ResidentialLow,
        build_generation: 0,
    })
}
