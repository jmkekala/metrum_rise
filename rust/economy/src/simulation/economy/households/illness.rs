// SPDX-License-Identifier: GPL-3.0-or-later

//! Illness (`CIV-04`, `docs/economy.md#illness-civ-04`): once a day, at its own daily phase, a well
//! resident may fall ill, by a hash of its seed and the day, and an illness ends by itself. Who is
//! ill is one byte of the agent (`Agent::ill`): the schedule reads it to keep the ill at home, the
//! happiness of their household to feel it, a pupil's school day to skip it. An employer counts its
//! ill workers (`Building::ill_workers`) and makes that much less.

use super::HouseholdSystem;
use super::happiness::CityAir;
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::economy::agents::AgentSystem;
use crate::simulation::economy::agents::ages::{ELDER_AGE, age_on, illness_draw};
use crate::simulation::economy::definitions::{RuntimeEconomyCatalog, RuntimeEconomyTuning};

// The service that halves the chance to fall ill of those it serves.
const HEALTH_CARE: &str = "health_care";

// A chance of `usual` in 10,000, twice that with heavy smoke at home or an empty pantry, `harmed`,
// and half with health care, `cared`.
fn chance(usual: u32, harmed: bool, cared: bool) -> u32 {
    usual * (1 + u32::from(harmed)) / (1 + u32::from(cared))
}

impl HouseholdSystem {
    /// Resident `agent_idx`'s illness on `day`, at its daily phase: one more day of it, its end
    /// after the last, or for a well resident the chance to fall ill. A resident without a birth day
    /// or a household never falls ill. O(1): a hash, and for the few whose draw is low one cell of
    /// the smoke; no allocation.
    #[allow(clippy::too_many_arguments)]
    pub fn live_illness(
        &mut self,
        agent_idx: usize,
        day: u32,
        agents: &mut AgentSystem,
        allocator: &mut BuildingAllocator,
        air: CityAir,
        catalog: &RuntimeEconomyCatalog,
        tuning: &RuntimeEconomyTuning,
    ) {
        let rules = &tuning.illness;
        let ill = agents.ill[agent_idx];
        if ill >= rules.days {
            agents.agents.ill[agent_idx] = 0;
            allocator.count_ill_worker(agents.work_building[agent_idx], false);
            self.day_totals.recovered += 1;
            return;
        }
        if ill > 0 {
            agents.agents.ill[agent_idx] = ill + 1;
            return;
        }
        let Some(age) = age_on(agents.birth_day[agent_idx], day) else {
            return;
        };
        let Some(household) = self.households.get(agents.household_id[agent_idx]) else {
            return;
        };
        let usual = if age >= ELDER_AGE { rules.elder_chance } else { rules.chance };
        let draw = illness_draw(agents.schedule_seed[agent_idx], day);
        if draw >= chance(usual, true, false) {
            return;
        }
        let smoky = (allocator.buildings.get(household.home_building_id))
            .is_some_and(|home| air.at(home).smoke >= tuning.happiness.smoke_full);
        let health_care = (catalog.resource_runtime_id_for_id(HEALTH_CARE))
            .map_or(0, |resource| catalog.home_service_bit(resource));
        let cared = household.happiness.services_served & health_care != 0;
        if draw < chance(usual, smoky || household.stock_days == 0.0, cared) {
            agents.fall_ill(agent_idx);
            allocator.count_ill_worker(agents.work_building[agent_idx], true);
            self.day_totals.fell_ill += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::happiness_fixtures::Air;
    use super::*;
    use crate::simulation::buildings::allocator::indexed_test_building;
    use crate::simulation::economy::agents::{
        ACTIVITY_HOME, ACTIVITY_WORK, AGE_ADULT, AGE_CHILD, AGE_ELDER, HouseholdAgeComposition,
        NO_BIRTH_DAY, TRANSIT_IN_BUILDING,
    };
    use crate::simulation::economy::definitions::{
        load_runtime_economy_catalog, load_runtime_economy_tuning,
    };
    use crate::simulation::zoning::ZoneType;

    const DAY: u32 = 40;

    // A family of a child of 10, an adult of 30 and an elder of 65, indoors with food and savings.
    struct Family {
        households: HouseholdSystem,
        agents: AgentSystem,
        allocator: BuildingAllocator,
        air: Air,
    }

    impl Family {
        fn new() -> Self {
            let mut allocator = BuildingAllocator::new();
            allocator.buildings.push(indexed_test_building(
                "test:home".to_owned(),
                ZoneType::Residential,
                0,
            ));
            let mut agents = AgentSystem::new();
            let mut households = HouseholdSystem::new();
            let family = HouseholdAgeComposition {
                child_count: 1,
                adult_count: 1,
                elder_count: 1,
                ..Default::default()
            };
            let carrier = agents.spawn_household_arrival_carrier(0, 3, family, 0, 0.0, 0.0);
            agents.current_building[carrier] = 0;
            agents.transit[carrier] = TRANSIT_IN_BUILDING;
            assert!(households.materialize_arrival_carrier(carrier, &mut agents, &allocator, DAY));
            households.households[0].stock_days = 3.0;
            for i in 0..agents.len() {
                let age = match agents.age_group[i] {
                    AGE_CHILD => 10,
                    AGE_ADULT => 30,
                    _ => 65,
                };
                agents.birth_day[i] = DAY as i32 - age;
                agents.ill[i] = 0;
            }
            Self { households, agents, allocator, air: Air::clear() }
        }

        fn member(&self, group: u8) -> usize {
            (0..self.agents.len()).find(|&i| self.agents.age_group[i] == group).unwrap()
        }

        fn live(&mut self, member: usize, day: u32) -> u8 {
            self.households.live_illness(
                member,
                day,
                &mut self.agents,
                &mut self.allocator,
                self.air.view(),
                &load_runtime_economy_catalog().unwrap(),
                &load_runtime_economy_tuning().unwrap(),
            );
            self.agents.ill[member]
        }

        // Whether `member`, well, falls ill on `DAY` with a seed that draws `draw`.
        fn falls_ill(&mut self, member: usize, draw: u32) -> bool {
            self.agents.schedule_seed[member] =
                (0..).find(|&seed| illness_draw(seed, DAY) == draw).unwrap();
            self.agents.ill[member] = 0;
            self.live(member, DAY) == 1
        }
    }

    // Over 100,000 seeds and over the days of one: 1 % and 3 %, doubled once, halved.
    #[test]
    fn residents_fall_ill_at_their_rates() {
        let rules = load_runtime_economy_tuning().unwrap().illness;
        const DRAWS: u32 = 100_000;
        for (usual, harmed, cared, percent) in [
            (rules.chance, false, false, 1.0),
            (rules.chance, true, false, 2.0),
            (rules.chance, false, true, 0.5),
            (rules.chance, true, true, 1.0),
            (rules.elder_chance, false, false, 3.0),
            (rules.elder_chance, true, false, 6.0),
            (rules.elder_chance, false, true, 1.5),
        ] {
            let chance = chance(usual, harmed, cared);
            let share = |ill: usize| ill as f64 / f64::from(DRAWS) * 100.0;
            let people = share((0..DRAWS).filter(|&seed| illness_draw(seed, 7) < chance).count());
            let days = share((0..DRAWS).filter(|&day| illness_draw(7, day) < chance).count());
            for found in [people, days] {
                assert!((found / percent - 1.0).abs() < 0.1, "{found:.3} % against {percent} %");
            }
        }
        assert_eq!(illness_draw(3, 9), illness_draw(3, 9));
    }

    // Each limit to the draw: a child and an adult at 100 and an elder at 300, an empty pantry or
    // full smoke at home doubles it, both no more than one, and health care halves it.
    #[test]
    fn smoke_and_hunger_double_the_chance_once_and_health_care_halves_it() {
        let catalog = load_runtime_economy_catalog().unwrap();
        let care = catalog.home_service_bit(catalog.resource_runtime_id_for_id(HEALTH_CARE).unwrap());
        assert_ne!(care, 0);
        for (group, usual) in [(AGE_CHILD, 100), (AGE_ADULT, 100), (AGE_ELDER, 300)] {
            let mut family = Family::new();
            let member = family.member(group);
            let limit = |family: &mut Family, chance: u32, what: &str| {
                assert!(family.falls_ill(member, chance - 1), "{group}: {what}");
                assert!(!family.falls_ill(member, chance), "{group}: {what}");
            };
            limit(&mut family, usual, "well fed in clean air");
            family.households.households[0].happiness.services_served = !care;
            limit(&mut family, usual, "every other service");
            family.households.households[0].happiness.services_served = care;
            limit(&mut family, usual / 2, "health care");
            family.households.households[0].stock_days = 0.0;
            limit(&mut family, usual, "health care and hunger");
            family.households.households[0].happiness.services_served = 0;
            limit(&mut family, usual * 2, "hunger");
            family.air.smoke_west_of(1_000.0, 60.0);
            limit(&mut family, usual * 2, "hunger and smoke");
            family.households.households[0].stock_days = 3.0;
            limit(&mut family, usual * 2, "smoke");
            family.air.smoke_west_of(1_000.0, 59.0);
            limit(&mut family, usual, "less smoke");
            family.air.smoke_west_of(1_000.0, 60.0);
            family.households.households[0].home_building_id = usize::MAX;
            limit(&mut family, usual, "no home to be smoky");
        }
    }

    // Five days whatever the draws, then well; the day's counts say so. The job stays, one at work in
    // its own home stops, a trip not begun is off, and nobody without a birth day falls ill.
    #[test]
    fn an_illness_lasts_five_days_and_keeps_the_job() {
        let mut family = Family::new();
        let adult = family.member(AGE_ADULT);
        family.agents.work_building[adult] = 0;
        family.agents.activity[adult] = ACTIVITY_WORK;
        family.agents.planned_target_building[adult] = 0;
        family.agents.planned_activity[adult] = ACTIVITY_WORK;
        assert!(family.falls_ill(adult, 0));
        assert_eq!(family.agents.work_building[adult], 0);
        assert_eq!(family.agents.activity[adult], ACTIVITY_HOME);
        assert_eq!(family.agents.planned_target_building[adult], usize::MAX);
        assert_eq!(family.allocator.buildings[0].ill_workers, 1);
        let course: Vec<_> = (1..=5)
            .map(|day| (family.live(adult, DAY + day), family.allocator.buildings[0].ill_workers))
            .collect();
        assert_eq!(course, [(2, 1), (3, 1), (4, 1), (5, 1), (0, 0)]);
        let totals = &family.households.day_totals;
        assert_eq!((totals.fell_ill, totals.recovered), (1, 1));

        let mut most = 0;
        for day in 0..20_000 {
            most = most.max(family.live(adult, DAY + day));
        }
        assert_eq!(most, 5);

        family.agents.birth_day[adult] = NO_BIRTH_DAY;
        assert!(!family.falls_ill(adult, 0));
    }
}
