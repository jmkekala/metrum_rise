// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared demand value types and constants of the planning; the action types' are below, in `sim`.

pub(super) use metrum_rise_sim::simulation::economy::demand::types::*;

pub(super) const DEMAND_HOURLY_CADENCE_FRACTION: f32 = 1.0 / 24.0;
pub(super) const RESIDENTIAL_SPAWN_VACANT_SLOT_RESERVE_RATIO: f32 = 0.10;

#[derive(Clone, Copy, Debug, Default)]
pub struct UseTuningF32 {
    pub residential: f32,
    pub(crate) commercial: f32,
    pub(crate) industrial: f32,
}

impl UseTuningF32 {
    pub(super) fn get(&self, use_kind: DemandUse) -> f32 {
        match use_kind {
            DemandUse::Residential => self.residential,
            DemandUse::Commercial => self.commercial,
            DemandUse::Industrial => self.industrial,
        }
    }

    pub(super) fn get_mut(&mut self, use_kind: DemandUse) -> &mut f32 {
        match use_kind {
            DemandUse::Residential => &mut self.residential,
            DemandUse::Commercial => &mut self.commercial,
            DemandUse::Industrial => &mut self.industrial,
        }
    }

    pub(crate) fn as_array(self) -> [f32; 3] {
        [self.residential, self.commercial, self.industrial]
    }
}
