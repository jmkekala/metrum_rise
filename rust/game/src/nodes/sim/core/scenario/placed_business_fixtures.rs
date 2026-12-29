// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `placed_business_cases` that other test modules use too.

use crate::assets::asset::PlacementMode;
use crate::nodes::sim::core::road_commit::RoadCommitRequest;
use crate::nodes::sim::core::state::SimCore;
use godot::prelude::Vector3;
use std::time::Instant;

const FOOD_FACTORY: &str = "kuopio-test:building.industrial.food_processing_factory_1";

// Registers `test:<name>`: the food factory's building on `profile`, placed by the player.
pub(super) fn register_mill(core: &mut SimCore, name: &str, profile: &str) -> String {
    let mut manifest = (core.allocator.registry.get(FOOD_FACTORY).unwrap().manifest).clone();
    manifest.asset_id = name.to_owned();
    let building = manifest.building.as_mut().unwrap();
    building.placement_mode = PlacementMode::Explicit;
    building.zone_type = None;
    building.density = None;
    building.economy_profile = Some(profile.to_owned());
    building.private_business = true;
    manifest.validate().expect("a placed business's manifest");
    (core.allocator.registry).register("test", manifest, String::new());
    core.refresh_after_asset_registry();
    format!("test:{name}")
}

// A road of the given lanes through `points`, joined to what it meets.
pub(super) fn lay_road(
    core: &mut SimCore,
    points: &[(f32, f32)],
    fwd_lanes: i32,
    bkw_lanes: i32,
) {
    let outcome = core.commit_road(
        RoadCommitRequest {
            points: (points.iter())
                .map(|&(x, z)| Vector3::new(x, 0.0, z))
                .collect(),
            fwd_lanes,
            bkw_lanes,
            snap_to_existing_roads: true,
            profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
            median: None,
            parking: crate::simulation::network::graph::RoadParking::NONE,
            attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
            preview: None,
        },
        Instant::now(),
        Default::default(),
    );
    assert!(outcome.rejection_reason.is_empty(), "{}", outcome.rejection_reason);
    // The parcel book's job is finished outside the pool, as the frame does.
    if let Some(completion) = core.parcel_book_completion() {
        completion.wait();
    }
    core.finalize_network_render_products();
}
