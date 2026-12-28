// SPDX-License-Identifier: GPL-3.0-or-later

//! How high a person off the lanes stands (`RENDER-149`): on the ground the game knows, or on the
//! steps of the building's model before the door it leaves, enters or waits at. Drawing only: the
//! simulation's walkers stay on the ground.

use crate::assets::asset::door_steps::{STEPS_REACH_M, height_at};
use crate::nodes::sim::core::state::SimCore;
use crate::simulation::core::handles::Handle;
use crate::simulation::economy::agents::{
    MODE_CAR, TRANSIT_ACCESS_EGRESS, TRANSIT_ACCESS_INGRESS, TRANSIT_IN_BUILDING,
};
use crate::simulation::parking::ParkingTripPhase;
use godot::prelude::Vector2;

impl SimCore {
    /// The height walker `i`, off every lane, stands at when it is drawn at `at`: the ground's, and
    /// on it the steps before its door at the straight distance from that door. O(1) beside the
    /// ground's own query, and O(points) near a door with steps.
    pub(crate) fn walker_ground_y(&self, i: usize, at: Vector2) -> f32 {
        let ground = self.get_world_surface_height_internal(at);
        match self.walker_door(i) {
            Some(building) => ground + self.door_steps_m(building, at),
            None => ground,
        }
    }

    // The building whose door walker `i` leaves, enters or stands at. O(1).
    fn walker_door(&self, i: usize) -> Option<usize> {
        let a = &self.agents;
        match a.transit[i] {
            _ if a.transit_mode[i] == MODE_CAR && a.transit[i] != TRANSIT_IN_BUILDING => None,
            TRANSIT_IN_BUILDING | TRANSIT_ACCESS_EGRESS => Some(a.current_building[i]),
            // A walk from the door over the yard to the car counts as an arrival at the place.
            TRANSIT_ACCESS_INGRESS if a.parking_trip[i].phase == ParkingTripPhase::WalkToCar => {
                let host = self.parking.place_building(a.parking_trip[i].source)?;
                self.allocator.building_handles.resolve(Handle::from_bits(host))
            }
            TRANSIT_ACCESS_INGRESS => Some(a.target_building[i]),
            _ => None,
        }
    }

    // How high the steps before the door of `building` are at `at`, metres above the ground; 0 on
    // a building site, whose model does not stand yet. O(points).
    fn door_steps_m(&self, building: usize, at: Vector2) -> f32 {
        let Some(entrance) = self.allocator.entrances.get(building) else {
            return 0.0;
        };
        let far = at.distance_to(entrance.door_pos);
        if far > STEPS_REACH_M {
            return 0.0;
        }
        self.allocator
            .buildings
            .get(building)
            .filter(|row| !row.is_under_construction())
            .and_then(|row| self.allocator.registry.get(&row.asset_id))
            .map_or(0.0, |asset| height_at(&asset.door_steps, far))
    }
}
