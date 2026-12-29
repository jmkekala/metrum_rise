// SPDX-License-Identifier: GPL-3.0-or-later

//! The hearse of drive mode (`docs/vehicles.md` "The hearse"): the dead who wait to be fetched, and
//! the one the player has. The rules are in [`crate::simulation::economy::graveyards`].

use super::taxi_api::place_by_road;
use super::*;
use crate::simulation::core::handles::Handle;
use crate::simulation::economy::graveyards::LeftBecause;

#[godot_api(secondary)]
impl SimulationNode {
    /// Whether the player drives a hearse: the cemeteries' own leave them a body a day then. No
    /// longer: the one they have waits again. `false` when it could not be told now.
    /// `O(cemeteries)` plus a route plan for each hearse sent out.
    #[func]
    pub fn set_player_drives_hearse(&self, drives: bool) -> bool {
        self.leave_for_player(LeftBecause::Drives, drives)
    }

    /// Whether the city's phone tells the player of the dead: the cemeteries' own hearses leave them
    /// a body a day then too. `false` when it could not be told now. `O(cemeteries)` plus a route
    /// plan for each hearse sent out.
    #[func]
    pub fn set_player_is_told_of_dead(&self, is_told: bool) -> bool {
        self.leave_for_player(LeftBecause::IsTold, is_told)
    }

    /// `has_cemetery`, and `dead`: up to `most` of the dead who wait at a home by a road, the nearest `near` first: `home` and
    /// `cemetery` as [`Self::get_delivery_places`] gives a place, and `home_key` and
    /// `cemetery_key` for [`Self::take_dead`]. `false` while the simulation holds the core.
    /// `O(bodies not fetched, log of them)`.
    #[func]
    pub fn get_waiting_dead(&self, near: Vector3, most: i64) -> Variant {
        let Some(core) = self.try_lock_core() else {
            return false.to_variant();
        };
        let near = Vector2::new(near.x, near.z);
        let handles = &core.allocator.building_handles;
        let mut found: Vec<(f32, usize, usize)> = (core.households.graveyards.waiting())
            .filter_map(|(cemetery, fetch)| {
                let home = handles.resolve(fetch.home)?;
                let b = &core.allocator.buildings[home];
                Some((near.distance_to(Vector2::new(b.center_x, b.center_y)), home, cemetery))
            })
            .collect();
        found.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
        // Two who died in one home are one job after the other.
        found.dedup_by_key(|&mut (_, home, cemetery)| (home, cemetery));
        let dead = found
            .into_iter()
            .filter_map(|(_, home, cemetery)| {
                Some(vdict! {
                    "home": place_by_road(&core, home, "residential")?,
                    "cemetery": place_by_road(&core, cemetery, "cemetery")?,
                    "home_key": handles.handle(home).to_bits() as i64,
                    "cemetery_key": handles.handle(cemetery).to_bits() as i64,
                })
            })
            .take(usize::try_from(most).unwrap_or(0))
            .collect::<Array<VarDictionary>>();
        let has_cemetery = !core.households.graveyards.yards().is_empty();
        vdict! { "has_cemetery": has_cemetery, "dead": dead }.to_variant()
    }

    /// The player takes the body that waits at the home `home_key` for the cemetery
    /// `cemetery_key`: 1 when it is theirs, 0 when none waits there any more, -1 when it could not
    /// be asked now. `O(cemeteries + bodies not fetched)`.
    #[func]
    pub fn take_dead(&self, home_key: i64, cemetery_key: i64) -> i64 {
        let Some(mut core) = self.try_lock_core() else {
            return -1;
        };
        let [home, cemetery] = [home_key, cemetery_key].map(|key| Handle::from_bits(key as u64));
        i64::from(core.households.graveyards.take(cemetery, home))
    }

    /// The body the player has waits again, for them or for a hearse of the city. `false` when it
    /// could not be told now. `O(cemeteries + bodies not fetched)`.
    #[func]
    pub fn return_dead(&self) -> bool {
        let Some(mut core) = self.try_lock_core() else {
            return false;
        };
        core.households.graveyards.give_back();
        core.send_hearses();
        true
    }

    /// The body the player has is in its grave. `false` when it could not be told now.
    /// `O(cemeteries)`.
    #[func]
    pub fn bury_dead(&self) -> bool {
        let Some(mut core) = self.try_lock_core() else {
            return false;
        };
        core.households.graveyards.bury_carried();
        true
    }
}

impl SimulationNode {
    fn leave_for_player(&self, why: LeftBecause, on: bool) -> bool {
        let Some(mut core) = self.try_lock_core() else {
            return false;
        };
        let day = core.time.day_index;
        core.households.graveyards.leave_for_player(why, on, day);
        core.send_hearses();
        true
    }
}
