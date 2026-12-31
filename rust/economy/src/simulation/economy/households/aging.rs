// SPDX-License-Identifier: GPL-3.0-or-later

//! Residents' lives (`ECON-69`, `docs/economy.md#ages-econ-69`): a child is born to an adult of
//! 20 to 39 and comes of age, an adult retires and an elder dies by its age, one game day being
//! one year. Each is decided at the
//! resident's own daily phase, after its wage; the dead leave from a queue in the removal
//! window. A resident without a birth day never ages.

use super::HouseholdSystem;
use super::employment::release_worker;
use super::enrolment::{can_finish_school, finish_studies, is_student};
use super::metrics::household_is_housed;
use super::service_visits::active_household_replenishment_carrier;
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::economy::agents::ages::{
    ADULT_AGE, ELDER_AGE, NO_BIRTH_DAY, age_on, birth_due, death_age,
};
use crate::simulation::economy::agents::{
    ACTIVITY_HOME, ACTIVITY_SHOPPING, AGE_ADULT, AGE_CHILD, AGE_ELDER, AgentHandle, AgentSystem,
    NO_MEMBER, TRANSIT_IN_BUILDING,
};
use crate::simulation::economy::definitions::{
    EducationTier, RuntimeEconomyCatalog, load_runtime_economy_catalog,
};
use crate::simulation::parking::ParkingSystem;

/// Members at which a household has no further child. Its flat's size is not read: a family may
/// outgrow its home.
pub(crate) const BIRTH_MAX_MEMBERS: u16 = 6;
// Adults up to which a household has children. A grown child living with its parents has none, so
// no parent is ever the one to move out from its child.
const BIRTH_MAX_ADULTS: u16 = 2;

impl HouseholdSystem {
    /// Applies resident `agent_idx`'s age on `day` at its daily phase: a child of 18 who is no
    /// student ([`is_student`]) becomes an adult with the schooling it has earned; an adult of 65
    /// loses its job, then becomes an elder; a resident at its death age queues its death, once, after its household's children of 18 came of age, whose own
    /// phases may be later in the day. Returns whether a child came of age, whose access to the
    /// household car the caller republishes. O(1), O(members) on a change; no allocation but the
    /// queue's growth.
    pub fn age_resident(
        &mut self,
        agent_idx: usize,
        day: u32,
        agents: &mut AgentSystem,
        allocator: &mut BuildingAllocator,
        catalog: &RuntimeEconomyCatalog,
    ) -> bool {
        let birth_day = agents.birth_day[agent_idx];
        let household_id = agents.household_id[agent_idx];
        if birth_day == NO_BIRTH_DAY || household_id >= self.households.len() {
            return false;
        }
        let age = day as i32 - birth_day;
        match agents.age_group[agent_idx] {
            AGE_CHILD if age >= ADULT_AGE && !is_student(agent_idx, age, agents) => {
                agents.agents.age_group[agent_idx] = AGE_ADULT;
                finish_studies(agent_idx, agents, allocator);
                self.day_totals.came_of_age += 1;
                self.recount_household(household_id, agents, allocator, catalog);
                true
            }
            AGE_ADULT if age >= ELDER_AGE => {
                // The job goes first: the workplace's count and the household's employed adults
                // both follow a worker of working age only.
                let work = agents.work_building[agent_idx];
                if work < allocator.buildings.len() {
                    release_worker(&mut self.households, agents, allocator, agent_idx, work);
                }
                agents.agents.age_group[agent_idx] = AGE_ELDER;
                self.day_totals.retired += 1;
                self.recount_household(household_id, agents, allocator, catalog);
                false
            }
            AGE_ELDER if age == death_age(agents.schedule_seed[agent_idx]) => {
                self.queue_death(agent_idx, day, agents, allocator, catalog)
            }
            _ => false,
        }
    }

    // Queues the death of resident `agent_idx` after its household's children of 18 came of age;
    // whether any did. O(members).
    pub(super) fn queue_death(
        &mut self,
        agent_idx: usize,
        day: u32,
        agents: &mut AgentSystem,
        allocator: &mut BuildingAllocator,
        catalog: &RuntimeEconomyCatalog,
    ) -> bool {
        self.deaths.push_back(agents.agent_handle(agent_idx));
        self.bring_children_of_age(agent_idx, day, agents, allocator, catalog)
    }

    // Whether a child under 18 lives with resident `agent_idx` and no grown member younger than it.
    // The youngest grown member of an arrived family lives to its death age with every child grown
    // (`arrival_age`), so sparing it leaves no household with children only. O(members).
    pub(super) fn children_depend_on(
        &self,
        agent_idx: usize,
        day: u32,
        agents: &AgentSystem,
    ) -> bool {
        let mut child = false;
        for member in agents.household_members(agents.household_id[agent_idx]) {
            if agents.age_group[member] != AGE_CHILD {
                if agents.birth_day[member] > agents.birth_day[agent_idx] {
                    return false;
                }
            } else {
                child |= age_on(agents.birth_day[member], day).is_none_or(|age| age < ADULT_AGE);
            }
        }
        child
    }

    /// Resident `agent_idx`'s chance of a child on `day`, after its age ([`Self::age_resident`]):
    /// when one is due ([`birth_due`]) and the household has a home, at most two adults and fewer
    /// than [`BIRTH_MAX_MEMBERS`] members, the child is created inside the home with the
    /// household's car, born on `day`. Returns whether one was. O(1), O(members) on a birth, which
    /// allocates nothing but the new resident.
    pub fn bear_child(
        &mut self,
        agent_idx: usize,
        day: u32,
        agents: &mut AgentSystem,
        allocator: &BuildingAllocator,
        catalog: &RuntimeEconomyCatalog,
    ) -> bool {
        let birth_day = agents.birth_day[agent_idx];
        let household_id = agents.household_id[agent_idx];
        if birth_day == NO_BIRTH_DAY
            || household_id >= self.households.len()
            || agents.age_group[agent_idx] != AGE_ADULT
            || !birth_due(agents.schedule_seed[agent_idx], birth_day, day)
        {
            return false;
        }
        let household = &self.households[household_id];
        debug_assert_eq!(
            usize::from(household.member_count),
            agents.household_members(household_id).count(),
            "household {household_id} was not recounted"
        );
        if !household_is_housed(household, allocator) {
            self.births.unhoused += 1;
            return false;
        }
        if household.adult_count > BIRTH_MAX_ADULTS {
            self.births.third_adult += 1;
            return false;
        }
        if household.member_count >= BIRTH_MAX_MEMBERS {
            self.births.full += 1;
            return false;
        }
        let home = household.home_building_id;
        let building = &allocator.buildings[home];
        let (x, y) = allocator
            .entrances
            .get(home)
            .map_or((building.center_x, building.center_y), |entrance| {
                (entrance.door_pos.x, entrance.door_pos.y)
            });
        let child = agents.spawn_housed_agent_with_age_group(home, x, y, AGE_CHILD);
        agents.agents.birth_day[child] = day as i32;
        agents.agents.parking_trip[child].vehicle = agents.parking_trip[agent_idx].vehicle;
        agents.assign_household_id(child, household_id);
        self.recount_household(household_id, agents, allocator, catalog);
        self.day_totals.born += 1;
        true
    }

    // Makes adults of the children who are 18 on `day` in the household of `dying`, a resident just
    // queued to die; whether any was. While an adult or an elder with days to live stays with
    // them, students go on studying and one who may finish school today waits for its own phase
    // (`ECON-78`); without one they are adults now, with the schooling they have. O(members), and
    // where a child lives with a second elder one look through the queue.
    fn bring_children_of_age(
        &mut self,
        dying: usize,
        day: u32,
        agents: &mut AgentSystem,
        allocator: &mut BuildingAllocator,
        catalog: &RuntimeEconomyCatalog,
    ) -> bool {
        let household_id = agents.household_id[dying];
        if !agents.household_members(household_id).any(|i| agents.age_group[i] == AGE_CHILD) {
            return false;
        }
        let guarded = agents.household_members(household_id).any(|member| {
            match agents.age_group[member] {
                AGE_CHILD => false,
                AGE_ELDER => {
                    let death = death_age(agents.schedule_seed[member]);
                    age_on(agents.birth_day[member], day).is_none_or(|age| age < death)
                        && !self.deaths.contains(&agents.handles.handle(member))
                }
                // One who dies on its 65th birthday is no elder yet.
                _ => member != dying,
            }
        });
        let mut came_of_age = 0;
        let mut member = agents.first_household_member(household_id);
        while member != NO_MEMBER {
            let birth_day = agents.birth_day[member];
            if agents.age_group[member] == AGE_CHILD
                && birth_day != NO_BIRTH_DAY
                && day as i32 - birth_day >= ADULT_AGE
                && !(guarded
                    && (agents.education[member] != EducationTier::None as u8
                        || can_finish_school(member, agents, 1)))
            {
                agents.agents.age_group[member] = AGE_ADULT;
                finish_studies(member, agents, allocator);
                came_of_age += 1;
            }
            member = agents.next_household_member(member);
        }
        if came_of_age > 0 {
            self.day_totals.came_of_age += came_of_age;
            self.recount_household(household_id, agents, allocator, catalog);
        }
        came_of_age > 0
    }

    /// One slot of the `deaths` queue: takes up to `quota` of the residents at the end of their
    /// lives, oldest first, and removes each who may die now ([`Self::may_die_now`]); another
    /// goes back to the tail. A last member's household leaves the city with its money, as a
    /// departing one does. Each is then buried on `day` from its home (`Graveyards::bury`,
    /// `ECON-74`). The caller serves only in the hour's removal window. Returns how many died.
    /// O(1) with nothing queued, else O(quota × (members + yards)), plus a household removal's
    /// parallel remaps per last member.
    pub fn serve_deaths(
        &mut self,
        quota: usize,
        day: u32,
        agents: &mut AgentSystem,
        allocator: &mut BuildingAllocator,
        parking: &ParkingSystem,
    ) -> u32 {
        let due = quota.min(self.deaths.len());
        if due == 0 {
            return 0;
        }
        let catalog = load_runtime_economy_catalog()
            .unwrap_or_else(|err| panic!("could not load built-in runtime economy catalog: {err}"));
        agents.register_appended_household_members();
        let mut died = 0;
        let mut without_care = 0;
        // A request put back goes behind the `due` ones, so none is taken twice.
        for _ in 0..due {
            let Some(handle) = self.deaths.pop_front() else {
                break;
            };
            // One whose household left the city meanwhile resolves to nobody.
            let Some(agent_idx) = agents.resolve_agent(handle) else {
                continue;
            };
            if !self.may_die_now(agent_idx, handle, agents, parking) {
                self.deaths.push_back(handle);
                continue;
            }
            let household_id = agents.household_id[agent_idx];
            let home = agents.home_building[agent_idx];
            // Age queues nobody before its death age, so only an illness does.
            let death = death_age(agents.schedule_seed[agent_idx]);
            without_care +=
                u32::from(age_on(agents.birth_day[agent_idx], day).is_some_and(|age| age < death));
            self.hospitals.drop_call(agent_idx, agents);
            agents.remove_dead_resident(agent_idx, allocator);
            died += 1;
            if agents.first_household_member(household_id) == NO_MEMBER {
                self.remove_households(&mut vec![household_id], agents, allocator);
            } else {
                self.recount_household(household_id, agents, allocator, &catalog);
                let household = &self.households[household_id];
                debug_assert!(
                    household.adult_count + household.elder_count > 0,
                    "a death left household {household_id} with children only"
                );
            }
            // Neither step moves a building: `home` still names it.
            self.graveyards.bury(home, day, allocator, parking);
        }
        self.day_totals.died += died;
        self.day_totals.died_without_care += without_care;
        self.death_stats.record_slot(due, self.deaths.len());
        died
    }

    // Whether resident `agent_idx` is in nothing that its death would cut short: at home without
    // a trip, or, with no home to stand in, in no trip; and in neither case shopping for its
    // household or out with its car. O(1).
    fn may_die_now(
        &self,
        agent_idx: usize,
        handle: AgentHandle,
        agents: &AgentSystem,
        parking: &ParkingSystem,
    ) -> bool {
        let home = agents.home_building[agent_idx];
        let free = self.has_no_trip(agent_idx, agents);
        let at_home = stays_at_home(agent_idx, agents);
        let unhoused = home == usize::MAX && agents.activity[agent_idx] != ACTIVITY_SHOPPING;
        let borrows =
            parking.borrowed_by(agents.parking_trip[agent_idx].vehicle) == Some(handle);
        debug_assert!(
            !(free && at_home && home != usize::MAX && borrows),
            "resident {agent_idx} is idle at home and still has the car"
        );
        free && (at_home || unhoused) && !borrows
    }

    // Whether resident `agent_idx` is on no trip, waits for none and shops for nobody. O(1).
    fn has_no_trip(&self, agent_idx: usize, agents: &AgentSystem) -> bool {
        agents.target_building[agent_idx] == usize::MAX
            && agents.planned_target_building[agent_idx] == usize::MAX
            && !agents.departure_held(agent_idx)
            && !active_household_replenishment_carrier(agent_idx, agents, &self.households)
    }

    /// Whether resident `agent_idx` is idle inside its home. O(1).
    pub(super) fn is_idle_at_home(&self, agent_idx: usize, agents: &AgentSystem) -> bool {
        agents.home_building[agent_idx] != usize::MAX
            && stays_at_home(agent_idx, agents)
            && self.has_no_trip(agent_idx, agents)
    }
}

// Whether resident `agent_idx` is at home and not at work there. O(1).
fn stays_at_home(agent_idx: usize, agents: &AgentSystem) -> bool {
    agents.transit[agent_idx] == TRANSIT_IN_BUILDING
        && agents.activity[agent_idx] == ACTIVITY_HOME
        && agents.current_building[agent_idx] == agents.home_building[agent_idx]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::economy::agents::household_age_composition;

    // `ECON-69`, the applicant bound: families as the border draws them live to their ends with
    // the oldest member's phase first in each day and each death served at once, the worst order
    // for the children, and no child is ever left alone, also when an adult dies on the day its
    // youngest child turns 18.
    #[test]
    fn no_child_outlives_its_household_even_when_a_parent_dies_on_its_eighteenth_birthday() {
        let catalog = load_runtime_economy_catalog().unwrap();
        let mut allocator = BuildingAllocator::new();
        let mut agents = AgentSystem::new();
        let mut households = HouseholdSystem::new();
        let parking = ParkingSystem::default();
        const FAMILIES: u64 = 3_000;
        for seed in 0..FAMILIES {
            let size = 1 + (seed % 6) as u16;
            let composition = household_age_composition(1, seed as usize, size);
            let carrier =
                agents.spawn_household_arrival_carrier(usize::MAX, size, composition, 0, 0.0, 0.0);
            households.unhouse_arrival_carrier(carrier, &mut agents, &allocator, 0);
        }
        let residents = agents.len() as u32;
        // Nobody has a home: each resident stands in no building, idle.
        for i in 0..agents.len() {
            agents.transit[i] = TRANSIT_IN_BUILDING;
            agents.current_building[i] = usize::MAX;
            agents.next_replan_time[i] = 0.0;
        }
        let mut by_age: Vec<_> = (0..agents.len())
            .map(|i| (agents.birth_day[i], agents.agent_handle(i)))
            .collect();
        by_age.sort_unstable_by_key(|&(birth_day, handle)| (birth_day, handle.to_bits()));
        let mut on_the_birthday = 0;
        for day in 1..=90 {
            for &(_, handle) in &by_age {
                let Some(i) = agents.resolve_agent(handle) else {
                    continue;
                };
                let household = agents.household_id[i];
                let was_child = agents.age_group[i] == AGE_CHILD;
                let grown =
                    households.age_resident(i, day, &mut agents, &mut allocator, &catalog);
                on_the_birthday += u32::from(grown && !was_child);
                households.serve_deaths(2, day, &mut agents, &mut allocator, &parking);
                assert!(households.deaths.is_empty(), "an idle resident dies at once");
                let mut members = agents.household_members(household).peekable();
                assert!(
                    members.peek().is_none()
                        || members.any(|member| agents.age_group[member] != AGE_CHILD),
                    "day {day}: household {household} is children only"
                );
            }
        }
        assert!(on_the_birthday > 0, "a parent died on its child's eighteenth birthday");
        assert_eq!((agents.len(), households.households.len()), (0, 0), "all lives ended");
        assert_eq!(households.day_totals.died, residents);
    }

    // A child comes only to a housed home of at most two adults and fewer than six members, and
    // only on a parent's due day; each due birth that does not come is counted at its test.
    #[test]
    fn children_are_born_only_where_two_adults_or_one_have_a_home_and_room() {
        let catalog = load_runtime_economy_catalog().unwrap();
        let mut allocator = BuildingAllocator::new();
        allocator.buildings.push(crate::simulation::buildings::allocator::indexed_test_building(
            "test:home".to_owned(),
            crate::simulation::zoning::ZoneType::Residential,
            0,
        ));
        let day = 40;
        // `groups` of one household, its first adult 25 and due today; what its birth adds.
        let bear = |groups: &[u8], age: i32, homes: usize, due: bool| {
            let mut agents = AgentSystem::new();
            let mut households = HouseholdSystem::new();
            let count = |group| groups.iter().filter(|&&g| g == group).count() as u16;
            let composition = crate::simulation::economy::agents::HouseholdAgeComposition {
                child_count: count(AGE_CHILD),
                adult_count: count(AGE_ADULT),
                elder_count: count(AGE_ELDER),
                ..Default::default()
            };
            let size = groups.len() as u16;
            let carrier =
                agents.spawn_household_arrival_carrier(0, size, composition, 0, 0.0, 0.0);
            agents.current_building[carrier] = 0;
            agents.transit[carrier] = TRANSIT_IN_BUILDING;
            assert!(households.materialize_arrival_carrier(carrier, &mut agents, &allocator, day));
            households.households[0].home_building_id = homes;
            let parent = (0..agents.len()).find(|&i| agents.age_group[i] == groups[0]).unwrap();
            let birth_day = day as i32 - age;
            agents.birth_day[parent] = birth_day;
            agents.schedule_seed[parent] = (0..)
                .find(|&seed| birth_due(seed, day as i32 - 25, day) == due)
                .unwrap();
            let car = crate::simulation::core::handles::Handle::from_bits(7);
            agents.parking_trip[parent].vehicle = car;
            let before = agents.len();
            let born = households.bear_child(parent, day, &mut agents, &allocator, &catalog);
            assert_eq!(agents.len(), before + usize::from(born));
            agents.assert_household_members_match_rebuild();
            let household = &households.households[0];
            assert_eq!(usize::from(household.member_count), agents.len());
            if born {
                let child = before;
                assert_eq!(agents.birth_day[child], day as i32);
                assert_eq!(agents.age_group[child], AGE_CHILD);
                assert_eq!((agents.home_building[child], agents.current_building[child]), (0, 0));
                assert_eq!(agents.household_id[child], 0);
                assert!(agents.parking_trip[child].vehicle == car);
                assert!(!agents.has_car[child]);
                assert_eq!(household.child_count, count(AGE_CHILD) + 1);
            }
            (households.day_totals.born, households.births)
        };
        use super::super::data::BirthTotals;
        let refused = BirthTotals::default();
        let none = (0, refused);
        let born = (1, refused);
        let full = (0, BirthTotals { full: 1, ..refused });
        let third_adult = (0, BirthTotals { third_adult: 1, ..refused });
        let unhoused = (0, BirthTotals { unhoused: 1, ..refused });
        let (c, a, e) = (AGE_CHILD, AGE_ADULT, AGE_ELDER);
        assert_eq!(bear(&[a], 25, 0, true), born);
        assert_eq!(bear(&[a, a], 25, 0, true), born);
        assert_eq!(bear(&[a, a, c, c, c], 25, 0, true), born);
        assert_eq!(bear(&[a, a, c, c, c, c], 25, 0, true), full);
        assert_eq!(bear(&[a, a, a], 25, 0, true), third_adult);
        assert_eq!(bear(&[a, a, e], 25, 0, true), born);
        assert_eq!(bear(&[a, a], 25, usize::MAX, true), unhoused);
        assert_eq!(bear(&[a, a], 25, 0, false), none);
        for age in [18, 19, 40, 64] {
            assert_eq!(bear(&[a, a], age, 0, true), none, "aged {age}");
        }
        assert_eq!(bear(&[e, a], 25, 0, true), none, "an elder");
        assert_eq!(bear(&[c, a], 25, 0, true), none, "a child");
    }

    // Without a birth day nobody ages or has a child, whatever the day.
    #[test]
    fn a_resident_without_a_birth_day_never_ages() {
        let catalog = load_runtime_economy_catalog().unwrap();
        let mut allocator = BuildingAllocator::new();
        let mut agents = AgentSystem::new();
        let mut households = HouseholdSystem::new();
        let composition = household_age_composition(0, 0, 3);
        let carrier =
            agents.spawn_household_arrival_carrier(usize::MAX, 3, composition, 0, 0.0, 0.0);
        households.unhouse_arrival_carrier(carrier, &mut agents, &allocator, 0);
        agents.birth_day.fill(NO_BIRTH_DAY);
        let groups = agents.age_group.clone();
        for day in [0, 65, 90, 100_000] {
            for i in 0..agents.len() {
                assert!(!households.age_resident(i, day, &mut agents, &mut allocator, &catalog));
                assert!(!households.bear_child(i, day, &mut agents, &allocator, &catalog));
            }
        }
        assert_eq!(agents.age_group, groups);
        assert!(households.deaths.is_empty());
    }
}
