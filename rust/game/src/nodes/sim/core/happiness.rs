// SPDX-License-Identifier: GPL-3.0-or-later

//! What a household's happiness (`CIV-03`, `docs/happiness.md`) reads of the whole city: the smoke
//! and noise at its home, the garbage beside its bins and when its street was last swept. The
//! causes and the score's step are the economy's
//! ([`crate::simulation::economy::households::happiness`]); the household's daily phase, the
//! inspector and the `metrum-game` query all read through [`SimCore::cause_inputs`].

use super::state::SimCore;
use crate::simulation::economy::definitions::{
    RuntimeEconomyCatalog, RuntimeEconomyTuning, load_runtime_economy_catalog,
    load_runtime_economy_tuning,
};
use crate::simulation::economy::households::happiness::{
    CauseInputs, CityAir, HomeHappiness, Surroundings,
};
use crate::simulation::zoning::ZoneType;

impl SimCore {
    /// What the causes of household `household_id`'s happiness read now. O(members + its home's
    /// bins + its road's lanes), no allocation and no search.
    pub(crate) fn cause_inputs(
        &self,
        household_id: usize,
        catalog: &RuntimeEconomyCatalog,
        tuning: &RuntimeEconomyTuning,
    ) -> CauseInputs {
        let home = self.households.households[household_id].home_building_id;
        let around = if home < self.allocator.buildings.len() {
            self.surroundings(home, tuning.happiness.garbage_left_days)
        } else {
            Surroundings::default()
        };
        self.households.cause_inputs(
            household_id,
            self.time.day_index,
            self.fiscal_policy.food_aid_days,
            around,
            catalog,
            tuning,
            &self.allocator,
            &self.agents,
        )
    }

    // Smoke, noise, garbage and the street at building `i`. O(its bins + its road's lanes).
    fn surroundings(&self, i: usize, garbage_days: u32) -> Surroundings {
        let air = CityAir { config: &self.config, smoke: &self.pollution, noise: &self.noise };
        Surroundings {
            garbage_left: self.garbage_is_left(i, garbage_days),
            unswept_min: self.street_unswept_min(i),
            ..air.at(&self.allocator.buildings[i])
        }
    }

    /// The happiness of the households that live in building `building`, for when somebody looks.
    /// O(households + theirs × members).
    pub(crate) fn home_happiness(&self, building: usize) -> HomeHappiness {
        let catalog = load_runtime_economy_catalog().expect("validated economy catalog");
        let tuning = load_runtime_economy_tuning().expect("validated economy tuning");
        let mut happiness = HomeHappiness::default();
        for (id, household) in self.households.households.iter().enumerate() {
            if household.home_building_id == building && household.member_count > 0 {
                let inputs = self.cause_inputs(id, &catalog, &tuning);
                happiness.add(household.happiness.score, &inputs, &tuning.happiness);
            }
        }
        happiness
    }

    /// The mean happiness home building `building` lacks to rise a level (`CIV-09`), or none when
    /// its families, whose happiness `home` is, have it or no model of the next level exists.
    pub(crate) fn happiness_to_rise(&self, building: usize, home: &HomeHappiness) -> Option<u8> {
        let row = self.allocator.buildings.get(building)?;
        if row.zone_type != ZoneType::Residential {
            return None;
        }
        let target = self.allocator.registry.get(self.allocator.upgrade_target(row)?)?;
        let level = target.manifest.building.as_ref()?.level;
        let tuning = load_runtime_economy_tuning().expect("validated economy tuning");
        let limit = tuning.happiness.home_rises_from(level);
        (!home.mean_at_least(limit)).then_some(limit)
    }
}
