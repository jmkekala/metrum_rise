// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `family` that other test modules use too.

use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::tests::temp_save_path;
use crate::nodes::sim::core::tests::parking_fixtures::{commit, register_lot};
use crate::simulation::core::config::WorldConfig;
use crate::simulation::economy::agents::HouseholdAgeComposition;

// The largest household admission draws (`MAX_STARTER_IMMIGRANT_HOUSEHOLD_SIZE`): two adults,
// one elder, three children; one more than the car's five seats.
pub(super) const SIZE: u16 = 6;

pub(super) const COMPOSITION: HouseholdAgeComposition = HouseholdAgeComposition {
    adult_count: 2,
    elder_count: 1,
    child_count: 3,
    schooling: crate::simulation::economy::agents::AdultSchooling::NONE,
};

pub(super) const FRAME_S: f64 = 1.0 / 60.0;

pub(super) const SPEED: f32 = 8.0;

// The road, the home and the border on the home's side.
pub(super) fn road_and_home() -> (SimCore, u32) {
    let mut c = SimCore::new(
        WorldConfig::new(2048.0, 1024.0, 16.0, 10.0)
            .with_terrain_resolution(2.0),
    );
    c.treasury.balance = 1_000_000.0;
    commit(&mut c, (-600.0, 0.0), (600.0, 0.0));
    let id = register_lot(&mut c);
    c.place_service_building_internal(&id, 0.0, -30.0).unwrap();
    c.publish_pending_building_site_changes();
    let border = if c.allocator.entrances[0].side == -1 {
        c.region_graph.edge(0).start_node
    } else {
        c.region_graph.edge(0).end_node
    };
    (c, border)
}

// Frames until `done`, at most `limit`; the frames taken.
pub(super) fn step_until(c: &mut SimCore, limit: usize, done: impl Fn(&SimCore) -> bool) -> usize {
    for frame in 0..limit {
        if done(c) {
            return frame;
        }
        c.step_frame(FRAME_S);
    }
    assert!(done(c), "not done after {limit} frames");
    limit
}

// Every agent's position, state and household, bit for bit, and the household count.
pub(super) fn digest(c: &SimCore) -> Vec<u64> {
    let mut out = vec![c.households.households.len() as u64, c.agents.len() as u64];
    for i in 0..c.agents.len() {
        out.extend([
            u64::from(c.agents.pos_x[i].to_bits()) << 32 | u64::from(c.agents.pos_y[i].to_bits()),
            u64::from(c.agents.transit[i]) << 8 | u64::from(c.agents.age_group[i]),
            c.agents.household_id[i] as u64,
            c.agents.current_building[i] as u64,
            c.agents.parking_trip[i].phase as u64,
        ]);
    }
    out
}

// Saves now, runs `frames` on, loads the save and runs the same frames again: both runs must
// end in the same state.
pub(super) fn continues_after_load(c: &mut SimCore, name: &str, frames: usize) {
    let path = temp_save_path(name);
    c.save_game_settled_at(path.to_str().unwrap(), None, 0)
        .unwrap();
    for _ in 0..frames {
        c.step_frame(FRAME_S);
    }
    let unsaved = digest(c);
    c.load_game_internal(path.to_str().unwrap()).unwrap();
    c.time.speed_multiplier = SPEED;
    for _ in 0..frames {
        c.step_frame(FRAME_S);
    }
    assert_eq!(digest(c), unsaved, "{name}: the loaded run differs");
    std::fs::remove_file(path).unwrap();
}
