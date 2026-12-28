// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `parking` that other test modules use too.

use crate::assets::AssetManifest;
use crate::nodes::sim::benchmark::road_edit::RoadEditMetrics;
use crate::nodes::sim::core::{RoadCommitRequest, SimCore};
use crate::simulation::core::config::WorldConfig;
use godot::prelude::Vector3;
use std::time::Instant;

pub(in crate::nodes::sim::core::tests) fn core() -> SimCore {
    let mut core = SimCore::new(
        WorldConfig::new(512.0, 512.0, 16.0, 10.0)
            .with_terrain_resolution(2.0),
    );
    core.treasury.balance = 1_000_000.0;
    commit(&mut core, (-120.0, 0.0), (120.0, 0.0));
    core
}

pub(super) fn commit(core: &mut SimCore, a: (f32, f32), b: (f32, f32)) {
    commit_with(core, a, b, crate::simulation::network::graph::RoadParking::NONE);
}

pub(super) fn commit_with(
    core: &mut SimCore,
    a: (f32, f32),
    b: (f32, f32),
    parking: crate::simulation::network::graph::RoadParking,
) {
    commit_before_its_frame(core, a, b, parking);
    core.publish_deferred_parking_frontages();
}

// The commit alone: the frame after it publishes its parking.
pub(super) fn commit_before_its_frame(
    core: &mut SimCore,
    a: (f32, f32),
    b: (f32, f32),
    parking: crate::simulation::network::graph::RoadParking,
) {
    let points = vec![Vector3::new(a.0, 0.0, a.1), Vector3::new(b.0, 0.0, b.1)];
    commit_points_before_its_frame(core, points, parking);
}

// [`commit_before_its_frame`] of a road through `points`.
pub(super) fn commit_points_before_its_frame(
    core: &mut SimCore,
    points: Vec<Vector3>,
    parking: crate::simulation::network::graph::RoadParking,
) {
    core.precompute_road_mesh_data();
    core.allocator
        .prepare_building_site_query_index(core.config.zone_cell_m);
    let outcome = core.commit_road(
        RoadCommitRequest {
            points,
            fwd_lanes: 1,
            bkw_lanes: 1,
            snap_to_existing_roads: true,
            preview: None,
            profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
            median: None,
            parking,
            attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
        },
        Instant::now(),
        RoadEditMetrics::default(),
    );
    assert!(outcome.committed, "{}", outcome.rejection);
    core.adopt_book_and_seal_take();
    core.transit_network.settle_cch();
}

pub(in crate::nodes::sim::core) fn register_lot(core: &mut SimCore) -> String {
    register_lot_toml(
        core,
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../godot/bootstrap/mods/parking/assets/building.parking.small_lot/asset.toml"
        )),
    )
}

pub(super) fn register_lot_toml(core: &mut SimCore, toml: &str) -> String {
    let mut manifest = AssetManifest::from_str(toml).unwrap();
    // The bounds the game imports from the lot's glb files.
    for part in &mut manifest.mesh_parts {
        part.imported_bounds = Some(match part.name.as_str() {
            "p_sign" => [[-0.3, 0.0, -0.03], [0.3, 2.6, 0.07]],
            _ => [[-0.12, 0.0, -0.1], [0.12, 1.36, 0.1]],
        });
    }
    let id = manifest.qualified_id("parking");
    core.allocator
        .registry
        .register("parking", manifest, String::new());
    id
}
