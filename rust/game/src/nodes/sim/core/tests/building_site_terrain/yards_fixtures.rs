// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `yards` that other test modules use too.

use crate::assets::AssetManifest;
use crate::nodes::sim::core::SimCore;
use crate::nodes::simulation_node::vegetation_api::{CANOPY_SALT, scatter_layer};
use godot::prelude::Vector2;

// House 1's 20 x 30 m lot: the fixture's house and entrance, a front walk to the street, a lawn
// round the rest, hedged on every side.
pub(super) fn register_lawn_yard(core: &mut SimCore) -> String {
    let mut manifest: AssetManifest = toml::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../benchmarks/fixtures/kuopio-terrain/building-site.toml"
    )))
    .unwrap();
    manifest.asset_id = "building.residential.lawn_yard".to_owned();
    manifest.mesh_parts[0].imported_bounds = Some([[-0.75, 0.0, -0.75], [0.75, 1.0, 0.75]]);
    manifest.site_surfaces[0].vertices =
        vec![[-1.5, -15.0], [1.5, -15.0], [1.5, -3.5], [-1.5, -3.5]];
    let building = manifest.building.as_mut().unwrap();
    building.lot_depth_cells = 3;
    building.yard_hedge = Some(crate::assets::asset::YardHedge {
        hedge: crate::assets::asset::YardHedgeKind::Clipped,
        edges: crate::assets::asset::LotEdge::ALL.to_vec(),
    });
    let id = format!("test:{}", manifest.asset_id);
    core.allocator
        .registry
        .register("test", manifest, String::new());
    id
}

pub(super) fn pad_centre(site: &crate::simulation::buildings::allocator::BuildingSiteClient) -> Vector2 {
    site.footprint_world.iter().copied().sum::<Vector2>() / site.footprint_world.len() as f32
}

// The hedge modules of `building`'s lot, in export order: position and drawn height.
pub(super) fn hedge_modules(core: &SimCore, building: usize) -> Vec<(Vector2, f32)> {
    let site = &core.allocator.building_sites[building];
    let (min_x, min_z, max_x, max_z) = site.lot_bounds();
    let origin = Vector2::new(min_x, min_z).floor() - Vector2::splat(2.0);
    let span = (max_x - min_x).max(max_z - min_z).ceil() + 4.0;
    let packed = scatter_layer(
        core,
        origin,
        span,
        core.vegetation.canopy_cell_m,
        CANOPY_SALT,
        true,
    );
    packed
        .as_chunks::<6>()
        .0
        .iter()
        // The three hedge modules' pins (13 to 15, `brush::is_hedge`), not the flowers and
        // garden plants after them (`PARCEL-54`): a garden's apple tree roots 0.25 m deep as a
        // tree does (`plant_sink`) and is no module of the hedge.
        .filter(|plant| plant[5] as u32 & 3 == 2 && (13..=15).contains(&(plant[5] as u32 >> 2)))
        .map(|plant| (Vector2::new(plant[0], plant[2]), plant[1]))
        .filter(|&(pos, _)| {
            (min_x - 1.0..=max_x + 1.0).contains(&pos.x)
                && (min_z - 1.0..=max_z + 1.0).contains(&pos.y)
        })
        .collect()
}
