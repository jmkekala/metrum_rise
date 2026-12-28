// SPDX-License-Identifier: GPL-3.0-or-later

//! How high a person off the lanes stands (`RENDER-149`): on the ground the game knows, or on the
//! steps of the building's model before the door it leaves, enters or waits at. Someone the
//! simulation does not move, as the player on foot, is bound to no building: the nearest door
//! decides ([`DoorsNear`]). Drawing only: the simulation's walkers stay on the ground.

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
        height_at(self.steps_of(building), far)
    }

    // The steps before the door of `building`, none on a building site. O(1).
    fn steps_of(&self, building: usize) -> &[[f32; 2]] {
        self.allocator
            .buildings
            .get(building)
            .filter(|row| !row.is_under_construction())
            .and_then(|row| self.allocator.registry.get(&row.asset_id))
            .map_or(&[], |asset| &asset.door_steps)
    }

    /// What the doors and their steps are read from. O(1).
    pub(crate) fn doors_key(&self) -> DoorsKey {
        DoorsKey {
            world_epoch: self.world_epoch,
            buildings: self.allocator.building_ref_revision(),
            building_state: self.allocator.building_visual_revision,
            entrances: self.allocator.entrance_ref_revision(),
            assets: self.allocator.registry.revision(),
        }
    }

    /// The doors round `at`, for whoever walks there; `None` while the entrances wait for their
    /// rebuild. O(sites in the 64 m site cells within `LOOK_M`).
    pub(crate) fn look_for_doors(&mut self, at: Vector2) -> Option<DoorsLook> {
        self.prepare_site_queries();
        let allocator = &self.allocator;
        if allocator.entrances_dirty || allocator.entrances.len() != allocator.buildings.len() {
            return None;
        }
        let reach = LOOK_M + STEPS_REACH_M;
        let mut doors = Vec::new();
        allocator
            .site_cells
            .visit([at.x - reach, at.y - reach, at.x + reach, at.y + reach], |building| {
                let door = allocator.entrances[building].door_pos;
                // A building without a door keeps the zero place.
                if door != Vector2::ZERO && door.distance_to(at) <= reach {
                    doors.push(Door {
                        building,
                        at: door,
                        floor_m: allocator.building_sites[building].support_height_m,
                        steps: self.steps_of(building).into(),
                    });
                }
            });
        // The cells list their sites in no order; of two doors as near the lower building decides.
        doors.sort_unstable_by_key(|door| door.building);
        Some(DoorsLook { key: self.doors_key(), at, doors })
    }
}

// The doors are read this far round a place, and again once somebody is `AGAIN_M` from it, so that
// they are known in time when the core is busy just then.
const LOOK_M: f32 = 48.0;
const AGAIN_M: f32 = 32.0;
// The player, and people of the player's jobs in other places.
const KEPT_LOOKS: usize = 4;
// Somebody asking from higher over the ground than this is on a roof; and a surface this far from
// the building's yard is another level's, as a tunnel's road under it.
const ROOF_M: f32 = 3.0;
const LEVEL_M: f32 = 2.0;

/// Moves with every change of a door, its steps or whether its building stands.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct DoorsKey {
    world_epoch: u64,
    buildings: u64,
    building_state: u64,
    entrances: u64,
    assets: u64,
}

// One building's door and the steps before it, none for most.
#[derive(Debug)]
struct Door {
    building: usize,
    at: Vector2,
    floor_m: f32,
    steps: Box<[[f32; 2]]>,
}

/// The doors within `LOOK_M` of a place and the steps' reach round it, as the core had them at `key`.
#[derive(Debug)]
pub(crate) struct DoorsLook {
    key: DoorsKey,
    at: Vector2,
    doors: Vec<Door>,
}

/// The doors near those whom the simulation does not move, kept between frames so that a question
/// takes the core only when they walk on or a building changes. Presentation state, never saved.
#[derive(Debug, Default)]
pub(crate) struct DoorsNear {
    looks: Vec<DoorsLook>,
}

impl DoorsNear {
    /// Whether the doors round `at` should be read anew: `key` moved, or none were read near it.
    pub(crate) fn wants_look(&self, at: Vector2, key: DoorsKey) -> bool {
        self.look_at(at)
            .is_none_or(|look| look.key != key || look.at.distance_to(at) > AGAIN_M)
    }

    /// Keeps `look` in place of those of an earlier state, and of the oldest when there are many.
    pub(crate) fn keep(&mut self, look: DoorsLook) {
        self.looks.retain(|kept| kept.key == look.key);
        if self.looks.len() == KEPT_LOOKS {
            self.looks.remove(0);
        }
        self.looks.push(look);
    }

    /// How high the steps are at `at` over the ground `ground_m` there, for somebody whose head room
    /// ends at `from_m`: those of the nearest door within their reach, whether it has any or not.
    /// O(doors within `LOOK_M`).
    pub(crate) fn steps_m(&self, at: Vector2, ground_m: f32, from_m: f32) -> f32 {
        if from_m > ground_m + ROOF_M {
            return 0.0;
        }
        let nearest = self.look_at(at).and_then(|look| {
            (look.doors.iter())
                .map(|door| (door.at.distance_to(at), door))
                .filter(|(far, _)| *far <= STEPS_REACH_M)
                .min_by(|a, b| a.0.total_cmp(&b.0))
        });
        match nearest {
            Some((far, door)) if (door.floor_m - ground_m).abs() <= LEVEL_M => {
                height_at(&door.steps, far)
            }
            _ => 0.0,
        }
    }

    // The look with its middle nearest `at`, of those that know all the doors round it. O(1).
    fn look_at(&self, at: Vector2) -> Option<&DoorsLook> {
        (self.looks.iter())
            .map(|look| (look.at.distance_to(at), look))
            .filter(|(far, _)| *far <= LOOK_M)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, look)| look)
    }
}

#[cfg(test)]
#[path = "door_steps_tests.rs"]
mod tests;
