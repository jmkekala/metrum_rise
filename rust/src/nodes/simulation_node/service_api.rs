// SPDX-License-Identifier: GPL-3.0-or-later

//! The service vehicles (`docs/traffic.md` "Service vehicles") as drive mode and the street
//! sweeping see them; the rules are in [`crate::nodes::sim::core::service_fleet`].

use super::*;
use crate::nodes::sim::core::service_fleet::Doing;
use crate::nodes::sim::render::agent_inspection::building_details;

#[godot_api(secondary)]
impl SimulationNode {
    /// The city's service vehicles, eight floats each: id, duty (0 sweeps, 1 collects garbage),
    /// x, y, z, the turn (0 has the nose along -Z), speed and flags (1 on a street, 2 at bins).
    /// `false` while the simulation holds the core. `O(service vehicles)`.
    #[func]
    pub fn get_service_vehicles(&self) -> Variant {
        let Some(core) = self.try_lock_core() else {
            return false.to_variant();
        };
        let mut rows = Vec::new();
        for v in core.seen_services() {
            let y = if v.on_lane {
                v.at.y
            } else {
                core.get_world_surface_height_internal(Vector2::new(v.at.x, v.at.z))
            };
            let flags = u8::from(v.on_lane) | u8::from(v.works) << 1;
            rows.extend([
                v.id as f32,
                f32::from(v.duty as u8),
                v.at.x,
                y,
                v.at.z,
                (-v.dir.x).atan2(-v.dir.y),
                v.speed,
                f32::from(flags),
            ]);
        }
        PackedFloat32Array::from(rows).to_variant()
    }

    /// The service vehicle nearest `pos` (XZ) within `radius_m`: `id` and `off_m`, how far off its
    /// body is; empty without one. `O(service vehicles)`.
    #[func]
    pub fn pick_service_vehicle(&self, pos: Vector3, radius_m: f32) -> VarDictionary {
        let core = self.lock_core();
        core.service_near(Vector2::new(pos.x, pos.z), radius_m)
            .map_or_else(VarDictionary::new, |(id, off)| vdict! { "id": i64::from(id), "off_m": off })
    }

    /// Service vehicle `id` for its card: `active`, `render_id`, `duty` (0 sweeps, 1 collects
    /// garbage), `doing` (`round`, `to_bins`, `at_bins`, `home` or `at_base`), `place` (the building
    /// that goes with it, as in `get_agent_inspection`), `left_m`, `load` (0 to 1), `position` and
    /// `drawn_position` when it was drawn this frame. `active: false` once it is gone; only the drawn
    /// position while the simulation is busy. `O(service vehicles + its route)`.
    #[func]
    pub fn get_service_inspection(&self, id: i64, render_id: i64) -> VarDictionary {
        let drawn = self.drawn_car_origin(render_id)
            .map(|origin| Vector3::new(origin.x, origin.y, origin.z));
        let mut details = VarDictionary::new();
        if let Some(core) = self.try_lock_core() {
            let Some(v) = u32::try_from(id).ok().and_then(|id| core.service_closer(id)) else {
                return vdict! { "active": false };
            };
            let doing = match v.doing {
                Doing::Round => "round",
                Doing::ToBins => "to_bins",
                Doing::AtBins => "at_bins",
                Doing::Home => "home",
                Doing::AtBase => "at_base",
            };
            details = vdict! {
                "active": true,
                "render_id": v.render_id,
                "duty": v.duty as i64,
                "doing": doing,
                "place": v.place.map_or_else(VarDictionary::new, |i| building_details(&core, i)),
                "left_m": v.left_m,
                "load": v.load,
                "position": Vector3::new(v.at.x, core.get_world_surface_height_internal(Vector2::new(v.at.x, v.at.z)), v.at.z),
            };
        }
        if let Some(drawn) = drawn {
            details.set("drawn_position", drawn);
        }
        details
    }

    /// Keeps a garbage truck at the bins it stopped for a second longer: its helper is out.
    #[func]
    pub fn hold_service_vehicle(&self, id: i64) {
        if let (Some(mut core), Ok(id)) = (self.try_lock_core(), u32::try_from(id)) {
            core.hold_service(id);
        }
    }

    /// Whether the player collects the garbage: the city's trucks leave the bins alone then.
    /// `false` when it could not be told now.
    #[func]
    pub fn set_player_collects_garbage(&self, collects: bool) -> bool {
        let Some(mut core) = self.try_lock_core() else {
            return false;
        };
        core.services.player_collects = collects;
        true
    }
}
