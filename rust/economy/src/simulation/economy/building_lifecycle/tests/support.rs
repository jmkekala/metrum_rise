// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures of the building tests that run the live economy.

use super::*;
use crate::assets::asset::MeshPart;

// Gives the registered asset `qualified_id` (`pack:asset`) the 6 m x 8 m structure box behind
// its door that the demand tests' assets have (`PARCEL-12`, round p12-P1-2): without one no land
// use's recipe makes its plots and no parcel offers it (round p12-P1-4).
pub(super) fn give_structure_box(allocator: &mut BuildingAllocator, qualified_id: &str) {
    let (pack_id, _) = qualified_id.split_once(':').expect("a qualified asset id");
    let mut manifest = allocator.registry.get(qualified_id).unwrap().manifest.clone();
    manifest.mesh_parts = vec![MeshPart {
        imported_bounds: Some([[-3.0, 0.0, -7.5], [3.0, 6.0, 0.5]]),
        ..MeshPart::single_lod0("main", "lod0.glb")
    }];
    allocator.registry.register(pack_id, manifest, String::new());
}

// Places `asset_id` of `zone_type` on the free parcel `land` of `book` as the game places a
// queued spawn on parcels (`execute_single_demand_spawn_action` with the book), on flat ground;
// the new building's index (round p12-P1-4).
#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_on_free_parcel(
    allocator: &mut BuildingAllocator,
    book: &mut crate::simulation::parcels::book::ParcelBook,
    zone_cell_m: f32,
    profiles: &ZoningProfileRegistry,
    network: &mut TransitNetwork,
    graph: &RegionGraph,
    zone_type: ZoneType,
    land: LandId,
    asset_id: &str,
) -> Result<usize, String> {
    use crate::simulation::economy::demand::{DemandSpawnAction, DemandSystem};
    let demand = DemandSystem::new();
    let terrain = compiled_flat_test_terrain(network, graph);
    let action = DemandSpawnAction {
        parcel_id: land,
        asset_id: asset_id.to_owned(),
    };
    let execution = allocator.execute_single_demand_spawn_action(
        zone_type,
        &action,
        None,
        Some(book),
        zone_cell_m,
        profiles,
        graph,
        &network.lane_system,
        &network.roadbed,
        &terrain,
        demand.runtime_catalog(),
        demand.runtime_tuning(),
    );
    let of_use = match zone_type {
        ZoneType::Commercial => execution.commercial,
        ZoneType::Industrial => execution.industrial,
        _ => execution.residential,
    };
    match of_use.spawn_executed {
        1 => Ok(allocator.buildings.len() - 1),
        _ => Err(format!("{:?}", of_use.spawn_rejections)),
    }
}

// A Street stroke of `zone`'s low land use on both sides of a test street laid along +x from
// the origin, between `x0` and `x1` metres (`zone_stretch_in` 20 m off the centre line on each
// side): the parcels' twin of `paint_zone_rect` over a rectangle that holds both sides of that
// stretch (round p12-P1-4).
pub(super) fn zone_both_sides(
    book: &mut crate::simulation::parcels::book::ParcelBook,
    x0: f32,
    x1: f32,
    zone: ZoneType,
) {
    use crate::simulation::economy::demand::fixtures::zone_stretch_in;
    let mm = |m: f32| (m * 1000.0).round() as i64;
    for z in [-20_000, 20_000] {
        zone_stretch_in(book, [mm(x0), z], [mm(x1), z], zone);
    }
}
