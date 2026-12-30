// SPDX-License-Identifier: GPL-3.0-or-later

//! Household admission and arrived carrier materialization.

use super::data::{DailyHouseholdLedger, Household, HouseholdSystem};
use super::metrics::{household_demand_profile, stock_days};
use super::replenishment::{REPLENISHMENT_STABLE, stable_replenishment_offset_hours};
use crate::debug_log;
use crate::simulation::buildings::allocator::{Building, BuildingAllocator};
use crate::simulation::core::handles::Handle;
use crate::simulation::core::scheduler::SLOTS_PER_HOUR;
use crate::simulation::economy::agents::ages::{ELDER_AGE, arrival_age, arrival_school_days};
use crate::simulation::economy::agents::{
    AGE_ADULT, AGE_CHILD, AdultSchooling, AgentHandle, AgentSystem, HouseholdAgeComposition,
    NO_MEMBER, TRANSIT_IN_BUILDING,
};
use crate::simulation::economy::definitions::{
    RuntimeEconomyCatalog, RuntimeEconomyTuning, load_runtime_economy_catalog,
    load_runtime_economy_tuning,
};

/// A household the hour's actions slot admitted, waiting for the `admissions` queue to create
/// it and its arrival carrier (`SIM-02-J`): its claimed home, size and composition and the
/// border it arrives from. Saved in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueuedAdmission {
    /// The home whose vacancy admission claimed.
    pub home: Handle<Building>,
    /// Members, at least one.
    pub size: u16,
    /// Approved adults, elders and children, and the adults' schooling.
    pub composition: HouseholdAgeComposition,
    /// Border node the carrier sets out from; `u32::MAX` when a save found it gone.
    pub border_node: u32,
}

// Credit one admission costs: the hour's batch is created over one hour of slots.
const ADMISSION_CREDIT: u32 = SLOTS_PER_HOUR as u32;

// Gives every member of the household just created its birth day, `day` less the age its seed
// draws (`arrival_age`, `ECON-69`), and every adult the schooling its family was admitted with
// (`ECON-35`); a child has none yet and brings its earlier years' school days (`ECON-78`). A
// household with children has an adult: its composition comes from `household_age_composition`. O(members), no allocation.
fn assign_ages_and_schooling(
    household_id: usize,
    schooling: AdultSchooling,
    agents: &mut AgentSystem,
    day: u32,
) {
    let mut adults = 0;
    let youngest_adult = agents
        .household_members(household_id)
        .filter(|&member| agents.age_group[member] == AGE_ADULT)
        .map(|member| arrival_age(AGE_ADULT, agents.schedule_seed[member], 0))
        .min();
    let mut member = agents.first_household_member(household_id);
    while member != NO_MEMBER {
        let age_group = agents.age_group[member];
        debug_assert!(
            age_group != AGE_CHILD || youngest_adult.is_some(),
            "household {household_id} has a child and no adult"
        );
        let age = arrival_age(
            age_group,
            agents.schedule_seed[member],
            youngest_adult.unwrap_or(ELDER_AGE - 1),
        );
        agents.birth_day[member] = day as i32 - age;
        if age_group == AGE_ADULT {
            agents.education[member] = schooling.tier(adults) as u8;
            adults += 1;
        } else if age_group == AGE_CHILD {
            agents.schooling[member] = arrival_school_days(age);
        }
        member = agents.next_household_member(member);
    }
}

impl HouseholdSystem {
    /// Queues the hour's admitted households in admission order and starts the credit: one
    /// whole admission at once, then the waiting count per slot, so the batch is created over
    /// the following hour and the last one before the next actions slot. O(batch).
    pub fn queue_admissions(&mut self, admitted: impl IntoIterator<Item = QueuedAdmission>) {
        self.admission_requests.extend(admitted);
        self.admission_rate = self.admission_requests.len() as u32;
        if self.admission_rate > 0 {
            self.admission_credit = ADMISSION_CREDIT;
        }
    }

    /// Accrues one slot's admission credit; returns whether an admission waits. With nothing
    /// waiting the credit lapses. O(1).
    pub fn accrue_admission_credit(&mut self) -> bool {
        if self.admission_requests.is_empty() {
            self.admission_credit = 0;
            return false;
        }
        self.admission_credit = self.admission_credit.saturating_add(self.admission_rate);
        true
    }

    /// The oldest waiting admission when a whole credit pays for it. O(1).
    pub fn pop_due_admission(&mut self) -> Option<QueuedAdmission> {
        if self.admission_credit < ADMISSION_CREDIT {
            return None;
        }
        let admission = self.admission_requests.pop_front()?;
        self.admission_credit -= ADMISSION_CREDIT;
        Some(admission)
    }

    /// Publishes a successfully admitted carrier's claim before the next hourly recount.
    pub fn record_pending_arrival(&mut self, composition: HouseholdAgeComposition) {
        self.pending_arrivals.households += 1;
        self.pending_arrivals.adults += u32::from(composition.adult_count);
        self.pending_arrivals.elders += u32::from(composition.elder_count);
        self.pending_arrivals.children += u32::from(composition.child_count);
        let [_, secondary, higher] = composition.adults_by_tier();
        self.pending_arrivals.schooled_adults[0] += secondary;
        self.pending_arrivals.schooled_adults[1] += higher;
    }

    // Takes a materialized family off the pending count, as the next recount, which no longer
    // finds its carrier, would. Saturating: a carrier spawned without an admission (test
    // drivers) was never counted. O(1).
    fn record_materialized_arrival(&mut self, composition: HouseholdAgeComposition) {
        let pending = &mut self.pending_arrivals;
        pending.households = pending.households.saturating_sub(1);
        pending.adults = pending
            .adults
            .saturating_sub(u32::from(composition.adult_count));
        pending.elders = pending
            .elders
            .saturating_sub(u32::from(composition.elder_count));
        pending.children = pending
            .children
            .saturating_sub(u32::from(composition.child_count));
        let [_, schooled @ ..] = composition.adults_by_tier();
        for (pending, arrived) in pending.schooled_adults.iter_mut().zip(schooled) {
            *pending = pending.saturating_sub(arrived);
        }
    }

    /// Adds a household that moves in from outside to `home_building_id`, with its starting stock
    /// and money, and returns its index.
    pub fn admit_immigrant_household(
        &mut self,
        catalog: &RuntimeEconomyCatalog,
        tuning: &RuntimeEconomyTuning,
        home_building_id: usize,
        member_count: u16,
        age_composition: HouseholdAgeComposition,
    ) -> usize {
        let profile = household_demand_profile(catalog);
        let consumption_rate = profile.consumption_rate_per_resident;
        let target_days = profile.stock_target_days;
        let starting_stock_days = target_days.min(tuning.households.immigrant_starting_stock_days);

        let member_count = member_count.max(1);
        let starting_budget =
            tuning.households.immigrant_starting_budget_per_member * member_count as f32;
        crate::debug::money::record_change(
            crate::debug::money::MoneyFlow::ImmigrantCash,
            0.0,
            starting_budget,
        );
        let stock = member_count as f32 * consumption_rate * starting_stock_days;
        let mut household = self.new_household(
            catalog,
            home_building_id,
            member_count,
            age_composition,
            starting_budget,
            stock,
        );
        household.stock_days = starting_stock_days;
        self.found_household(household)
    }

    // The record of a household about to form in `home_building_id` with `budget` and `stock`: a
    // newcomer's counters, no job, no errand. It joins the store by [`Self::found_household`].
    // O(1).
    pub(super) fn new_household(
        &self,
        catalog: &RuntimeEconomyCatalog,
        home_building_id: usize,
        member_count: u16,
        age_composition: HouseholdAgeComposition,
        budget: f32,
        stock: f32,
    ) -> Household {
        let consumption_rate = household_demand_profile(catalog).consumption_rate_per_resident;
        Household {
            home_building_id,
            power_arrears: Default::default(),
            budget,
            stock,
            member_count,
            child_count: age_composition.child_count,
            adult_count: age_composition.adult_count,
            employed_adults: 0,
            unemployed_schooled: [0; 2],
            gross_daily_wages: 0.0,
            shopping_has_car: false,
            elder_count: age_composition.elder_count,
            consumption_rate,
            stock_days: stock_days(stock, member_count, consumption_rate),
            replenishment_state: REPLENISHMENT_STABLE,
            cooldown_hours: 0,
            replenishment_failure_count: 0,
            reserved_store_building_id: usize::MAX,
            reserved_amount: 0.0,
            reserved_total_cost: 0.0,
            shopping_agent: AgentHandle::NONE,
            shopping_timeout_hours_remaining: 0,
            supply_store: usize::MAX,
            stay_failure_days: 0,
            unhoused_days_elapsed: 0,
            unemployment_days_elapsed: 0,
            food_aid: Default::default(),
            happiness: super::happiness::HouseholdHappiness::at_start(),
            replenishment_offset_hours: stable_replenishment_offset_hours(
                home_building_id,
                self.households.len() as u32,
            ),
        }
    }

    // Appends `household` with its handle, its ledger window from its budget and its parking
    // event, which decides its car. Returns its index. O(1).
    pub(super) fn found_household(&mut self, household: Household) -> usize {
        // Restored household records may not have transient daily ledgers yet.
        self.ensure_daily_ledger_len();
        self.daily_ledgers.push(DailyHouseholdLedger {
            budget_before: household.budget,
            budget_after: household.budget,
            ..Default::default()
        });
        self.households.push(household);
        self.handles.register_appended(self.households.len());
        let household_id = self.households.len() - 1;
        self.parking_changes.push(self.handles.handle(household_id));
        household_id
    }

    /// Recounts the households still on their way in from [`AgentSystem::arrival_carriers`],
    /// dropping carriers that arrived or left, and those the admission queue holds.
    /// O(carriers in flight + queued admissions); replaces the scan of every agent
    /// (`SIM-02-E`).
    pub fn recount_pending_arrivals(&mut self, agents: &mut AgentSystem) {
        self.pending_arrivals = Default::default();
        // Admitted households the `admissions` queue has not created yet (`SIM-02-J`).
        for index in 0..self.admission_requests.len() {
            let composition = self.admission_requests[index].composition;
            self.record_pending_arrival(composition);
        }
        let mut carriers = std::mem::take(&mut agents.arrival_carriers);
        carriers.retain(|&carrier| {
            let Some(agent_idx) = agents
                .resolve_agent(carrier)
                .filter(|&agent_idx| agents.pending_household_size[agent_idx] > 0)
            else {
                return false;
            };
            self.record_pending_arrival(agents.pending_household_composition(agent_idx));
            true
        });
        agents.arrival_carriers = carriers;
    }

    /// Counts the schooled adults among the pending arrivals from the admission queue and the
    /// carriers under way, before a planning slot reads them (`ECON-35`). The saved counts stay
    /// as the last [`Self::recount_pending_arrivals`] took them, so the schooled ones, which are
    /// not saved, are read from what a loaded game holds as well. O(carriers in flight + queued
    /// admissions).
    pub fn recount_pending_schooling(&mut self, agents: &AgentSystem) {
        let queued = self.admission_requests.iter().map(|admission| admission.composition);
        let carried = (agents.arrival_carriers.iter())
            .filter_map(|&carrier| agents.resolve_agent(carrier))
            .filter(|&agent_idx| agents.pending_household_size[agent_idx] > 0)
            .map(|agent_idx| agents.pending_household_composition(agent_idx));
        self.pending_arrivals.schooled_adults =
            queued.chain(carried).fold([0; 2], |[secondary, higher], composition| {
                let adults = composition.adults_by_tier();
                [secondary + adults[1], higher + adults[2]]
            });
    }

    /// Turns an arrival carrier that reached its home into a resident household; false while
    /// it is still on its way or once it carries no household. O(household size).
    pub fn materialize_arrival_carrier(
        &mut self,
        agent_idx: usize,
        agents: &mut AgentSystem,
        allocator: &BuildingAllocator,
        day: u32,
    ) -> bool {
        let pending_size = agents.pending_household_size[agent_idx];
        let home = agents.home_building[agent_idx];
        if pending_size == 0
            || home >= allocator.buildings.len()
            || agents.transit[agent_idx] != TRANSIT_IN_BUILDING
            || agents.current_building[agent_idx] != home
        {
            return false;
        }
        let (catalog, household_id, composition) = self.admit_carried_household(agent_idx, agents, home);
        let home_door = allocator
            .entrances
            .get(home)
            .map(|entrance| entrance.door_pos);
        let carrier_age_group = composition.member_age_group(0);
        agents.materialize_household_carrier(agent_idx, household_id, carrier_age_group, home_door);
        for member_index in 1..pending_size {
            let (x, y) = home_door
                .map(|door| (door.x, door.y))
                .unwrap_or((agents.pos_x[agent_idx], agents.pos_y[agent_idx]));
            let age_group = composition.member_age_group(member_index);
            let resident_idx = agents.spawn_housed_agent_with_age_group(home, x, y, age_group);
            agents.assign_household_id(resident_idx, household_id);
        }
        // Counted from its members at once, as a reload rebuilds its car access from them.
        assign_ages_and_schooling(household_id, composition.schooling, agents, day);
        self.recount_household(household_id, agents, allocator, &catalog);
        for category in [crate::debug::Channel::Economy, crate::debug::Channel::Spawn] {
            debug_log!(
                category,
                "household arrival carrier materialized household_id={} size={} home_building={} carrier_agent={}",
                household_id,
                pending_size,
                home,
                agent_idx,
            );
        }
        true
    }

    // Creates the household arrival carrier `agent_idx` carries to `home` (`usize::MAX` for
    // none), counts its members as the day's arrivals and takes it off the pending count: the
    // one way in from outside the city. Returns the catalog its recount reads, the
    // household and its composition. O(1).
    fn admit_carried_household(
        &mut self,
        agent_idx: usize,
        agents: &AgentSystem,
        home: usize,
    ) -> (std::sync::Arc<RuntimeEconomyCatalog>, usize, HouseholdAgeComposition) {
        let catalog = load_runtime_economy_catalog().unwrap_or_else(|err| {
            panic!("could not load built-in economy catalog during carrier arrival: {err}")
        });
        let tuning = load_runtime_economy_tuning().unwrap_or_else(|err| {
            panic!("could not load built-in economy tuning during carrier arrival: {err}")
        });
        let composition = agents.pending_household_composition(agent_idx);
        let size = agents.pending_household_size[agent_idx];
        let household_id =
            self.admit_immigrant_household(&catalog, &tuning, home, size, composition);
        // The family is a resident now: leaving the pending count at once, not at the next
        // hourly recount, keeps its adults and transfer claims from counting twice (`ECON-28`).
        self.record_materialized_arrival(composition);
        self.day_totals.arrived += u32::from(size);
        (catalog, household_id, composition)
    }

    /// The family steps out of its parked car (`PARK-35`): arrival carrier `agent_idx`, which
    /// has just left the car on its walk to the door, becomes its household's first member where
    /// `exit_point(0)` puts it, and each other member `m` appears at `exit_point(m)` on the same
    /// walk ([`AgentSystem::spawn_member_beside_car`]); a member without a point (no door data)
    /// is created in the home as on a walk-in arrival. The household forms here, once: its
    /// carrier carries nothing after, so the arrival check finds nothing to do. The caller
    /// gives the points from the stopped vehicle's pose and doors
    /// (`ParkingSystem::car_exit_point`). False, with nothing changed, unless it carries a
    /// household to a home that stands. O(household size × route length), at the park event.
    pub fn materialize_parked_carrier(
        &mut self,
        agent_idx: usize,
        agents: &mut AgentSystem,
        allocator: &BuildingAllocator,
        day: u32,
        exit_point: impl Fn(usize) -> Option<godot::prelude::Vector2>,
    ) -> bool {
        let pending_size = agents.pending_household_size[agent_idx];
        let home = agents.home_building[agent_idx];
        if pending_size == 0 || home >= allocator.buildings.len() {
            return false;
        }
        let (catalog, household_id, composition) = self.admit_carried_household(agent_idx, agents, home);
        agents.adopt_household_carrier(agent_idx, household_id, composition.member_age_group(0));
        if let Some(point) = exit_point(0) {
            agents.pos_x[agent_idx] = point.x;
            agents.pos_y[agent_idx] = point.y;
        }
        let home_door = allocator.entrances.get(home).map(|entrance| entrance.door_pos);
        for member_index in 1..pending_size {
            let age_group = composition.member_age_group(member_index);
            let resident = match exit_point(usize::from(member_index)) {
                Some(point) => agents.spawn_member_beside_car(agent_idx, home, point, age_group),
                None => {
                    let door = home_door.unwrap_or(godot::prelude::Vector2::new(
                        agents.pos_x[agent_idx],
                        agents.pos_y[agent_idx],
                    ));
                    agents.spawn_housed_agent_with_age_group(home, door.x, door.y, age_group)
                }
            };
            agents.assign_household_id(resident, household_id);
        }
        assign_ages_and_schooling(household_id, composition.schooling, agents, day);
        self.recount_household(household_id, agents, allocator, &catalog);
        for category in [crate::debug::Channel::Economy, crate::debug::Channel::Spawn] {
            debug_log!(
                category,
                "household stepped out of its car household_id={} size={} home_building={} carrier_agent={}",
                household_id,
                pending_size,
                home,
                agent_idx,
            );
        }
        true
    }

    /// The household a drop-off brought steps out at its stop (`PARK-34`), as a family steps out
    /// of its own car (`PARK-35`): it forms here, once, every member a new resident of its home
    /// (the carrier drives on and is no member). Member `m` appears at `exit_point(m)` on the
    /// walk `walk` from the stop to the door (member 0 on it, the others on copies); a member
    /// without a point or with no walk is created in the home. Member 0 carries the household's
    /// car decision (its own car stored off the map, or none) for the household's publication.
    /// False, with nothing changed, unless the carrier carries a household to a home that
    /// stands. O(household size × route length), at the stop.
    pub fn materialize_dropped_off_carrier(
        &mut self,
        agent_idx: usize,
        agents: &mut AgentSystem,
        allocator: &BuildingAllocator,
        mut walk: Option<(
            crate::simulation::economy::agents::tick::BuiltTripPlan,
            crate::simulation::buildings::allocator::BuildingEntrance,
        )>,
        day: u32,
        exit_point: impl Fn(usize) -> Option<godot::prelude::Vector2>,
    ) -> bool {
        let pending_size = agents.pending_household_size[agent_idx];
        let home = agents.home_building[agent_idx];
        if pending_size == 0 || home >= allocator.buildings.len() {
            return false;
        }
        let (catalog, household_id, composition) = self.admit_carried_household(agent_idx, agents, home);
        let carried = agents.parking_trip[agent_idx];
        let trip = crate::simulation::parking::ParkingTrip {
            vehicle: carried.vehicle,
            destination: carried.destination,
            target: carried.target,
            phase: crate::simulation::parking::ParkingTripPhase::WalkToDoor,
            drop_off: true,
            ..Default::default()
        };
        let door = allocator.entrances.get(home).map_or(
            godot::prelude::Vector2::new(agents.pos_x[agent_idx], agents.pos_y[agent_idx]),
            |entrance| entrance.door_pos,
        );
        let mut walker = None;
        for member_index in 0..pending_size {
            let age_group = composition.member_age_group(member_index);
            let point = exit_point(usize::from(member_index));
            let resident = match (point, walker) {
                (Some(point), Some(walker)) => {
                    agents.spawn_member_beside_car(walker, home, point, age_group)
                }
                (Some(point), None) if member_index == 0 => match walk.take() {
                    Some((plan, origin)) => {
                        let first = agents
                            .spawn_member_on_walk(home, point, age_group, trip, plan, &origin);
                        walker = Some(first);
                        first
                    }
                    None => agents.spawn_housed_agent_with_age_group(home, door.x, door.y, age_group),
                },
                _ => agents.spawn_housed_agent_with_age_group(home, door.x, door.y, age_group),
            };
            if member_index == 0 {
                // The household's car decision, adopted at its publication.
                agents.parking_trip[resident].vehicle = carried.vehicle;
                agents.parking_trip[resident].arrival_ownership = carried.arrival_ownership;
            }
            agents.assign_household_id(resident, household_id);
        }
        assign_ages_and_schooling(household_id, composition.schooling, agents, day);
        self.recount_household(household_id, agents, allocator, &catalog);
        for category in [crate::debug::Channel::Economy, crate::debug::Channel::Spawn] {
            debug_log!(
                category,
                "household dropped off household_id={} size={} home_building={} carrier_agent={}",
                household_id,
                pending_size,
                home,
                agent_idx,
            );
        }
        true
    }

    /// Makes arrival carrier `agent_idx`, whose home goes before it arrives (a road, the player
    /// or redevelopment demolishes it; `ECON-29`), the household it carries, unhoused: the
    /// household an arrival creates at its home ([`Self::admit_immigrant_household`], its
    /// approved composition, an immigrant's budget and stock), with no home and a new unhoused
    /// household's counters. It leaves the pending arrival count at once, as a materialized
    /// family does. The carrier becomes its first member where it stands
    /// ([`AgentSystem::unhouse_household_carrier`]); the others, carried until now, are
    /// residents in no building at its position, as members displaced indoors wait. From here
    /// it is an unhoused household: the housing queue rehouses it by its own rule
    /// (`affordable_home`), or the exit rules take it. Returns the household. O(household
    /// size); the caller removes the home after.
    pub(crate) fn unhouse_arrival_carrier(
        &mut self,
        agent_idx: usize,
        agents: &mut AgentSystem,
        allocator: &BuildingAllocator,
        day: u32,
    ) -> usize {
        let pending_size = agents.pending_household_size[agent_idx];
        debug_assert!(pending_size > 0 && agents.household_id[agent_idx] == usize::MAX);
        let (catalog, household_id, composition) =
            self.admit_carried_household(agent_idx, agents, usize::MAX);
        // A household riding a drop-off (`PARK-34`) is all riders: the car turns back.
        let carried = agents.parking_trip[agent_idx];
        let first = if carried.drop_off {
            0
        } else {
            agents.unhouse_household_carrier(agent_idx, household_id, composition.member_age_group(0));
            1
        };
        let (x, y) = (agents.pos_x[agent_idx], agents.pos_y[agent_idx]);
        for member_index in first..pending_size {
            // Home `usize::MAX`: a resident in no building, not on the map.
            let resident = agents.spawn_housed_agent_with_age_group(
                usize::MAX,
                x,
                y,
                composition.member_age_group(member_index),
            );
            if member_index == 0 {
                // The household's car decision, adopted at its publication.
                agents.parking_trip[resident].vehicle = carried.vehicle;
                agents.parking_trip[resident].arrival_ownership = carried.arrival_ownership;
            }
            agents.assign_household_id(resident, household_id);
        }
        if carried.drop_off {
            agents.turn_drop_off_back(agent_idx);
        }
        assign_ages_and_schooling(household_id, composition.schooling, agents, day);
        self.recount_household(household_id, agents, allocator, &catalog);
        for category in [crate::debug::Channel::Economy, crate::debug::Channel::Spawn] {
            debug_log!(
                category,
                "household arrival carrier unhoused household_id={} size={} carrier_agent={}",
                household_id,
                pending_size,
                agent_idx,
            );
        }
        household_id
    }

    /// Makes every arrival carrier a save holds with no home (a save from before `ECON-29`,
    /// whose demolition left the family on its way in to nowhere) the unhoused household
    /// [`Self::unhouse_arrival_carrier`] makes of it now, and drops the trip it no longer has,
    /// so it loads as the running game would hold it. Load only: O(agents).
    pub(crate) fn unhouse_homeless_arrival_carriers(
        &mut self,
        agents: &mut AgentSystem,
        allocator: &BuildingAllocator,
        day: u32,
    ) {
        for agent_idx in 0..agents.len() {
            if agents.pending_household_size[agent_idx] == 0
                || agents.home_building[agent_idx] != usize::MAX
                || agents.household_id[agent_idx] != usize::MAX
            {
                continue;
            }
            self.unhouse_arrival_carrier(agent_idx, agents, allocator, day);
            agents.drop_taken_trip(agent_idx);
        }
    }

    /// Test driver: materializes every carrier at its home in dense order, then recounts.
    /// Returns the households and residents created.
    #[cfg(test)]
    pub(crate) fn materialize_arrived_household_carriers(
        &mut self,
        agents: &mut AgentSystem,
        allocator: &BuildingAllocator,
    ) -> (usize, usize) {
        let mut materialized = (0, 0);
        for agent_idx in 0..agents.len() {
            let members = usize::from(agents.pending_household_size[agent_idx]);
            if self.materialize_arrival_carrier(agent_idx, agents, allocator, 1) {
                materialized.0 += 1;
                materialized.1 += members;
            }
        }
        agents.rebuild_arrival_carriers();
        self.recount_pending_arrivals(agents);
        materialized
    }
}

/// Asserts that every member of `household_id`, created on `day`, has a birth day that puts its
/// age inside its group, a child's within its bounds by the youngest adult.
#[cfg(any(test, feature = "test-support"))]
pub fn assert_member_ages(agents: &AgentSystem, household_id: usize, day: u32) {
    use crate::simulation::economy::agents::{AGE_ELDER, NO_BIRTH_DAY, ages::death_age};
    let age = |member: usize| day as i32 - agents.birth_day[member];
    let youngest_adult = agents
        .household_members(household_id)
        .filter(|&member| agents.age_group[member] == AGE_ADULT)
        .map(age)
        .min();
    for member in agents.household_members(household_id) {
        assert_ne!(agents.birth_day[member], NO_BIRTH_DAY, "member {member}");
        let ages = match agents.age_group[member] {
            AGE_ADULT => 18..=64,
            AGE_ELDER => 65..=death_age(agents.schedule_seed[member]) - 1,
            _ => {
                let parent = youngest_adult.expect("a child has an adult");
                (parent - 52).max(0)..=(parent - 18).min(17)
            }
        };
        assert!(ages.contains(&age(member)), "member {member} aged {}", age(member));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::economy::agents::{NO_BIRTH_DAY, household_age_composition};

    // `ECON-69`: families housed at their door and families whose home went get their birth
    // days on the day they form; the carrier before it, and an agent spawned by hand, have none.
    #[test]
    fn a_new_households_members_get_their_birth_days() {
        let mut allocator = BuildingAllocator::new();
        allocator.buildings.push(crate::simulation::buildings::allocator::indexed_test_building(
            "test:home".to_owned(),
            crate::simulation::zoning::ZoneType::Residential,
            0,
        ));
        let mut agents = AgentSystem::new();
        let mut households = HouseholdSystem::new();
        let by_hand = agents.spawn_housed_agent(0, 0.0, 0.0);
        for seed in 0..400 {
            let (size, day) = (1 + (seed % 6) as u16, 1 + seed as u32);
            let composition = household_age_composition(0, seed, size);
            let carrier = agents.spawn_household_arrival_carrier(0, size, composition, 0, 0.0, 0.0);
            assert_eq!(agents.birth_day[carrier], NO_BIRTH_DAY);
            let household = households.households.len();
            if seed % 2 == 0 {
                agents.current_building[carrier] = 0;
                agents.transit[carrier] = TRANSIT_IN_BUILDING;
                assert!(households.materialize_arrival_carrier(
                    carrier, &mut agents, &allocator, day
                ));
            } else {
                households.unhouse_arrival_carrier(carrier, &mut agents, &allocator, day);
            }
            assert_eq!(agents.household_members(household).count(), usize::from(size));
            assert_member_ages(&agents, household, day);
        }
        assert_eq!(agents.birth_day[by_hand], NO_BIRTH_DAY);
    }

    #[test]
    fn admission_preserves_ledger_indices_after_restoring_bare_records() {
        let catalog = load_runtime_economy_catalog().unwrap();
        let tuning = load_runtime_economy_tuning().unwrap();
        let mut households = HouseholdSystem::new();
        households.admit_immigrant_household(
            &catalog,
            &tuning,
            0,
            1,
            crate::simulation::economy::agents::household_age_composition(0, 0, 1),
        );
        households.admit_immigrant_household(
            &catalog,
            &tuning,
            1,
            4,
            crate::simulation::economy::agents::household_age_composition(1, 1, 4),
        );
        households.households[0].budget = 1_234.0;
        households.households[1].budget = 4_321.0;
        // Bare records from older saves need their ledger slots before another admission.
        let mut restored = HouseholdSystem::new();
        restored.households = households.households;
        assert!(restored.daily_ledgers.is_empty());
        let admitted = restored.admit_immigrant_household(
            &catalog,
            &tuning,
            2,
            2,
            crate::simulation::economy::agents::household_age_composition(2, 2, 2),
        );
        assert_eq!(admitted, 2);
        assert_eq!(restored.daily_ledgers.len(), 3);
        for (household, ledger) in restored.households.iter().zip(&restored.daily_ledgers) {
            assert_eq!(ledger.budget_before, household.budget);
            assert_eq!(ledger.budget_after, household.budget);
        }
    }
}
