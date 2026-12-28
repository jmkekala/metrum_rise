// SPDX-License-Identifier: GPL-3.0-or-later

//! Regression tests for the Godot simulation-node bridge.

use super::async_terrain::{
    PayloadDeferral, TerrainPatchPayload, TerrainPatchPayloadAsyncState, TerrainPatchPayloadData,
    TerrainPatchPayloadKey, TerrainPatchPayloadRequest, WaterPatchPayloadAsyncState,
    WaterPatchPayloadKey, WaterPatchPayloadRequestState,
};
use super::*;
use crate::simulation::terrain::TerrainPatchSnapshot;
use super::fixtures::{test_core_with_flat_terrain, test_snap_graph, vegetation_test_core};

mod async_payload;
mod global_pool;
mod road_tool;
mod shutdown;

fn test_patch() -> TerrainPatchSnapshot {
    TerrainPatchSnapshot {
        patch_x: 0,
        patch_z: 0,
        sample_width: 2,
        sample_height: 2,
        texture_width: 2,
        texture_height: 2,
        inner_offset_x: 0,
        inner_offset_z: 0,
        world_origin_x: 0.0,
        world_origin_z: 0.0,
        world_size_x: 10.0,
        world_size_z: 10.0,
        height_data: vec![0.0; 4],
    }
}

fn vegetation_canopy_record_count(core: &SimCore) -> usize {
    // Six floats per record, one 510 m patch away from the world edge rejection band.
    super::vegetation_api::scatter_layer(
        core,
        Vector2::new(-255.0, -255.0),
        510.0,
        core.vegetation.canopy_cell_m,
        0,
        true,
    )
    .len()
        / 6
}

#[test]
fn vegetation_scatter_follows_the_saved_generator_parameters() {
    use crate::simulation::vegetation::VegetationConfig;

    let default_count =
        vegetation_canopy_record_count(&vegetation_test_core(VegetationConfig::default()));
    assert!(default_count > 0, "the default world should grow trees");

    // Clearing the world clears both layers, everywhere, not just outside stands.
    assert_eq!(
        vegetation_canopy_record_count(&vegetation_test_core(VegetationConfig {
            enabled: false,
            ..Default::default()
        })),
        0
    );

    // Coverage moves the stand threshold, so open-country density is the floor and in-stand
    // density the ceiling of what one patch can hold.
    let bare = vegetation_canopy_record_count(&vegetation_test_core(VegetationConfig {
        coverage: 0.0,
        ..Default::default()
    }));
    let solid = vegetation_canopy_record_count(&vegetation_test_core(VegetationConfig {
        coverage: 1.0,
        ..Default::default()
    }));
    assert!(
        bare < default_count && default_count < solid,
        "coverage did not order the patch population: {bare} / {default_count} / {solid}"
    );

    // Four times the stems per hectare is four times the candidate cells at one accept rate.
    let dense = vegetation_canopy_record_count(&vegetation_test_core(VegetationConfig {
        canopy_stems_per_ha: VegetationConfig::DEFAULT_CANOPY_STEMS_PER_HA * 4.0,
        ..Default::default()
    }));
    assert!(
        dense > default_count * 2,
        "quadrupled density produced {dense} against {default_count}"
    );

    // A different seed rearranges the same world without emptying or filling it.
    let reseeded = vegetation_canopy_record_count(&vegetation_test_core(VegetationConfig {
        seed: 9_871_234,
        ..Default::default()
    }));
    assert!(reseeded > 0 && reseeded < solid);
}

#[test]
fn vegetation_legacy_output_fingerprint() {
    use crate::simulation::vegetation::VegetationConfig;
    let mut fingerprints = Vec::new();
    for config in [
        VegetationConfig::default(),
        VegetationConfig {
            seed: 9871234,
            coverage: 0.85,
            ..Default::default()
        },
    ] {
        let core = vegetation_test_core(config);
        for (cell_m, salt, canopy) in [
            (core.vegetation.canopy_cell_m, 0, true),
            (core.vegetation.understory_cell_m, 64, false),
        ] {
            let origin = Vector2::new(-255.0, -255.0);
            let mut records =
                super::vegetation_api::scatter_layer(&core, origin, 510.0, cell_m, salt, canopy);
            // The fingerprints predate world-space packing; relative to the patch they are
            // bit-identical, because this is the subtraction the packing used to do.
            for record in records.as_chunks_mut::<6>().0 {
                record[0] -= origin.x;
                record[2] -= origin.y;
            }
            let fingerprint = records.iter().fold(0xcbf29ce484222325_u64, |h, v| {
                (h ^ u64::from(v.to_bits())).wrapping_mul(0x100000001b3)
            });
            fingerprints.push((records.len(), fingerprint));
        }
    }
    // Canopy retains the b6bf1c40 fingerprints. Understory now retains only the original
    // juniper and spruce slots, with the selected form pinned in each record.
    assert_eq!(
        fingerprints,
        vec![
            (1746, 11351230337380857993),
            (6390, 9013047058638740167),
            (4620, 3667363800515279275),
            (17406, 2098484143471382265)
        ]
    );
}
