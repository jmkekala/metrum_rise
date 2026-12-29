// SPDX-License-Identifier: GPL-3.0-or-later

//! Where people step out of a parked car.

pub use metrum_rise_sim::simulation::parking::doors::*;

impl super::ParkingSystem {
    /// Where member `member` of a household whose car stands at `place` steps out, world
    /// `[x, z]`, under the place's saved pose ([`exit_point`]: member 0 the driver unless
    /// `driver_stays`); `None` for a place that is gone. O(1).
    pub fn car_exit_point(
        &self,
        place: super::Handle<super::Place>,
        member: usize,
        left_hand_drive: bool,
        driver_stays: bool,
    ) -> Option<[f32; 2]> {
        let p = self.place_handles.resolve(place)?;
        let local = exit_point(&CAR_DOORS, member, left_hand_drive, driver_stays)?;
        Some(world_point(
            self.places.position[p],
            self.places.heading[p],
            local,
        ))
    }
}
