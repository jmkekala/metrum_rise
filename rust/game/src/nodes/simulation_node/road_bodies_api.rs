// SPDX-License-Identifier: GPL-3.0-or-later

//! Drive mode publishes only its latest pose, through a mailbox that never takes the core lock,
//! and asks who waits behind it.

use super::*;
use crate::simulation::economy::agents::{RoadBody, VEHICLE_GARBAGE_TRUCK, VEHICLE_SWEEPER};

#[godot_api(secondary)]
impl SimulationNode {
    /// Publishes the player's footprint in metres and the drive-mode yaw in radians.
    #[func]
    pub fn set_player_vehicle(
        &self, pos: Vector3, heading: f32, half_length: f32, half_width: f32, speed: f32, siren: bool,
    ) {
        let (s, c) = heading.sin_cos();
        let body = RoadBody {
            id: u32::MAX, pos, dir: Vector2::new(-s, -c),
            half_length, half_width, speed, siren,
        };
        let mut bodies = self.player_vehicle.lock().unwrap_or_else(|e| e.into_inner());
        match bodies.iter_mut().find(|b| b.id == u32::MAX) {
            Some(own) => *own = body,
            None => bodies.push(body),
        }
    }

    /// Removes the player's footprint at the next simulation tick.
    #[func]
    pub fn clear_player_vehicle(&self) {
        self.player_vehicle.lock().unwrap_or_else(|e| e.into_inner()).retain(|b| b.id != u32::MAX);
    }

    /// Replaces what else of the player's stands in the traffic's way, from the next tick on: a
    /// machine left standing, people at work round it. Six numbers each: x, y, z, yaw, half length and
    /// half width. Everybody stops for them and nobody honks.
    #[func]
    pub fn set_player_scene(&self, rows: PackedFloat32Array) {
        let mut bodies = self.player_vehicle.lock().unwrap_or_else(|e| e.into_inner());
        bodies.retain(|b| b.id == u32::MAX);
        bodies.extend(rows.as_slice().as_chunks::<6>().0.iter().zip(1..).map(|(r, nth)| {
            let (s, c) = r[3].sin_cos();
            RoadBody {
                id: u32::MAX - nth, pos: Vector3::new(r[0], r[1], r[2]), dir: Vector2::new(-s, -c),
                half_length: r[4], half_width: r[5], speed: 0.0, siren: false,
            }
        }));
    }

    /// The driver whom the player's standing car holds up though the street before it is free:
    /// where they are, for how many seconds and whether in one of the city's own vehicles (1), or empty. `false` while the simulation holds the
    /// core. `O(road bodies)`.
    #[func]
    pub fn get_driver_held_up(&self) -> Variant {
        let Some(core) = self.try_lock_core() else {
            return false.to_variant();
        };
        (core.agents.driver_held_by(u32::MAX, &core.transit_network))
            .map_or_else(PackedFloat32Array::new, |(at, s, i)| {
                let heavy = matches!(core.agents.vehicle_type[i], VEHICLE_GARBAGE_TRUCK | VEHICLE_SWEEPER);
                PackedFloat32Array::from([at.x, at.y, at.z, s, f32::from(u8::from(heavy))])
            })
            .to_variant()
    }
}
