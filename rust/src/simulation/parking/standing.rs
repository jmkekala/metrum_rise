// SPDX-License-Identifier: GPL-3.0-or-later

//! Vehicles drawn with the parked cars that stand on no place: no supply, no car of the store, no
//! agent and nothing in a save. Whoever stands them decides where and names them all again when
//! that changes; here they are only rows of their chunk, built, posed and published by the same
//! rebuild as its parked cars (`render.rs`). A world without one pays an emptiness test a rebuild.

use super::data::{GROUND_UNSOLVED, chunk_at};
use super::ParkingSystem;
use std::collections::BTreeMap;

/// A vehicle that stands in the open.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct StandingVehicle {
    /// What it is, as an agent's `vehicle_type`.
    pub(crate) vehicle_type: u8,
    /// The identity its look is drawn by, unlike any other's here; bit 62, a parking car's, clear.
    pub(crate) identity: u64,
    /// Whether the model's `load` part stays hidden.
    pub(crate) empty: bool,
    /// World XZ; it stands on the ground there.
    pub(crate) position: [f32; 2],
    /// Its tail's direction, as a bay's heading.
    pub(crate) heading: f32,
}

/// A standing vehicle in its chunk's list with its cached pose, as a place's `ground` columns.
#[derive(Clone, Debug)]
pub(super) struct Standing {
    pub(super) vehicle: StandingVehicle,
    pub(super) ground: [f32; 12],
    pub(super) ground_model: u8,
    pub(super) ground_follows: bool,
}

impl ParkingSystem {
    /// Whether any vehicle stands in the open. O(1).
    pub(crate) fn has_standing(&self) -> bool {
        !self.standing.is_empty()
    }

    /// Makes `wanted` the vehicles that stand in the open, instead of those that did. Only a
    /// chunk in which one appears, leaves, moves or changes is built again. O((S + W) log (S + W))
    /// for S standing and W wanted; allocates, so for edits and day closes, never a tick.
    pub(crate) fn show_standing(&mut self, wanted: &[StandingVehicle]) {
        let wanted: BTreeMap<u64, &StandingVehicle> =
            wanted.iter().map(|vehicle| (vehicle.identity, vehicle)).collect();
        let stays = |id: &u64, key: (i32, i32)| {
            wanted.get(id).is_some_and(|vehicle| chunk_at(vehicle.position) == key)
        };
        let gone: Vec<_> = (self.standing.iter())
            .filter(|&(id, &key)| !stays(id, key))
            .map(|(&id, &key)| (id, key))
            .collect();
        for (id, key) in gone {
            self.standing.remove(&id);
            let chunk = self.chunks.get_mut(&key).expect("a standing vehicle's chunk");
            chunk.standing.retain(|standing| standing.vehicle.identity != id);
            self.mark_dirty(key);
        }
        for (id, &vehicle) in wanted {
            let key = chunk_at(vehicle.position);
            let list = &mut self.chunks.entry(key).or_default().standing;
            let row = Standing {
                vehicle,
                ground: [0.0; 12],
                ground_model: GROUND_UNSOLVED,
                ground_follows: false,
            };
            match list.binary_search_by_key(&id, |standing| standing.vehicle.identity) {
                Ok(at) if list[at].vehicle == vehicle => continue,
                Ok(at) => list[at] = row,
                Err(at) => list.insert(at, row),
            }
            self.standing.insert(id, key);
            self.mark_dirty(key);
        }
    }

    // Forgets the pose of each vehicle standing in the open in chunk `key` where `changed` holds,
    // so the chunk is built again. O(them); one test in a world without one.
    pub(super) fn forget_standing_poses(
        &mut self,
        key: (i32, i32),
        changed: impl Fn([f32; 2]) -> bool,
    ) {
        if self.standing.is_empty() {
            return;
        }
        let mut forgot = false;
        for standing in self.chunks.get_mut(&key).map_or(&mut [][..], |chunk| &mut chunk.standing) {
            if changed(standing.vehicle.position) {
                standing.ground_model = GROUND_UNSOLVED;
                forgot = true;
            }
        }
        if forgot {
            self.mark_dirty(key);
        }
    }

    /// The vehicles standing in the open, by identity, for inspection. O(chunks + them).
    pub(crate) fn standing_vehicles(&self) -> Vec<StandingVehicle> {
        let mut all: Vec<_> = (self.chunks.values())
            .flat_map(|chunk| chunk.standing.iter().map(|standing| standing.vehicle))
            .collect();
        all.sort_unstable_by_key(|vehicle| vehicle.identity);
        debug_assert!(all.iter().map(|vehicle| &vehicle.identity).eq(self.standing.keys()));
        all
    }
}
