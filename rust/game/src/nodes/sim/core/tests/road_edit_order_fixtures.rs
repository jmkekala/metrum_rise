// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `road_edit_order` that other test modules use too.

use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::road_commit::RoadCommitRequest;
use crate::nodes::sim::core::tests::test_core;
use godot::prelude::{Vector2, Vector3};

pub(super) const ARM_M: f32 = 80.0;

// Stroke ends and lanes per direction.
pub(super) type Stroke = ([Vector2; 2], i32);

pub(super) fn committed(strokes: &[Stroke], order: &[usize], sloped: bool) -> SimCore {
    committed_on(512.0, strokes, order, sloped)
}

// As `committed`, on a square world `world_m` wide; the slope stays the 256 m one at the centre.
pub(super) fn committed_on(
    world_m: f32,
    strokes: &[Stroke],
    order: &[usize],
    sloped: bool,
) -> SimCore {
    committed_with(world_m, strokes, order, |core| {
        if sloped {
            slope(core);
        }
    })
}

// The reference harness's 2.5% slope across the 256 m around the centre.
pub(super) fn slope(core: &mut SimCore) {
    core.slope_terrain_internal(
        Vector2::ZERO,
        256.0,
        Vector2::new(-128.0, 0.0),
        0.0,
        Vector2::new(128.0, 0.0),
        6.4,
        20.0,
    );
}

// As `committed_on`, with the blank world's terrain shaped by `shape` first.
pub(super) fn committed_with(
    world_m: f32,
    strokes: &[Stroke],
    order: &[usize],
    shape: impl Fn(&mut SimCore),
) -> SimCore {
    let mut core = test_core();
    core.create_blank_world_internal(world_m, world_m, 8.0, 0.0)
        .expect("blank world");
    core.treasury.balance = 1.0e9;
    shape(&mut core);
    for &index in order {
        let surface = |core: &SimCore, point: Vector2| {
            Vector3::new(
                point.x,
                core.get_world_surface_height_internal(point),
                point.y,
            )
        };
        let (ends, lanes) = strokes[index];
        let points = ends.map(|point| surface(&core, point)).to_vec();
        let outcome = core.commit_road(
            RoadCommitRequest {
                points,
                fwd_lanes: lanes,
                bkw_lanes: lanes,
                snap_to_existing_roads: true,
                profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
                median: None,
                parking: crate::simulation::network::graph::RoadParking::NONE,
                attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
                preview: None,
            },
            std::time::Instant::now(),
            Default::default(),
        );
        assert!(outcome.committed, "stroke {index}: {}", outcome.rejection);
    }
    core
}
