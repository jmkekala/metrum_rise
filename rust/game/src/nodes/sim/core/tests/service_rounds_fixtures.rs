// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `service_rounds` that other test modules use too.

use crate::nodes::sim::core::street_scene::{add_street, blank_world_of, place_explicit, plane};
use crate::nodes::sim::core::tests::SimCore;
use godot::prelude::Vector2;

pub(super) const DEPOT: &str = "upkeep:building.government.katuvarikko";

pub(super) const STATION: &str = "upkeep:building.government.jateasema";

// Six streets in two blocks, with the depot and the waste station on the outer ones.
pub(super) fn town() -> SimCore {
    let mut core = blank_world_of(1024.0, |core| plane(core, Vector2::ZERO));
    let mods = concat!(env!("CARGO_MANIFEST_DIR"), "/../../godot/bootstrap/mods");
    crate::nodes::sim::core::tests::strand_dump_fixtures::use_packs(&mut core, mods);
    let at = Vector2::new;
    for street in [
        [at(-240.0, -120.0), at(240.0, -120.0)],
        [at(-240.0, 120.0), at(240.0, 120.0)],
        [at(-200.0, -160.0), at(-200.0, 160.0)],
        [at(0.0, -160.0), at(0.0, 160.0)],
        [at(200.0, -160.0), at(200.0, 160.0)],
    ] {
        add_street(&mut core, &street).unwrap();
    }
    core.precompute_road_mesh_data();
    core
}

pub(super) fn put(core: &mut SimCore, asset: &str, z: f32) -> usize {
    let mut why = String::new();
    for k in 0..12 {
        match place_explicit(core, asset, Vector2::new(-150.0 + 25.0 * k as f32, z)) {
            Ok(i) => return i,
            Err(refused) => why = refused,
        }
    }
    panic!("no room for {asset}: {why}")
}
