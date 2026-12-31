// SPDX-License-Identifier: GPL-3.0-or-later

//! Household housing resolution, relocation, and eviction.
//!
//! The `housing requests` queue serves them a few per slot (`SIM-02-J`): a household's hourly
//! phase queues its rehousing while it has no usable home, and its daily phase queues its
//! housing review. Both read the allocator's live vacancy lists, rehousing by level and lowest
//! building ID, reviews by level and nearest home, so each request costs a bounded search
//! instead of a planner built over every vacancy. The review of an unhappy household also looks for
//! a home away from smoke and noise or nearer its work (`CIV-03`, `docs/happiness.md`).

use super::happiness::{CityAir, longest_trip, smoke_and_noise_cost, trip_of};
use super::home_level::HomeLevelTerms;
use super::metrics::{
    household_has_independent_member, household_is_housed, household_reserve_days,
    level_tuning_value,
};
use super::requests::QueueStats;
use super::{Household, HouseholdSystem};
use crate::debug::Channel;
use crate::debug_log;
use crate::simulation::buildings::allocator::{Building, BuildingAllocator, ChunkBounds};
use crate::simulation::economy::accessibility::{
    chunk_for_point, min_possible_ring_distance_sq, scan_ring_chunks,
};
use crate::simulation::economy::agents::{AgentSystem, NO_MEMBER};
use crate::simulation::economy::definitions::{
    RuntimeEconomyCatalog, RuntimeEconomyTuning, load_runtime_economy_catalog,
    load_runtime_economy_tuning,
};
use crate::simulation::economy::fiscal::CityFiscalPolicy;

// An unhappy household looks for a home this many 512 m chunk rings around, 2 km and more.
const UNHAPPY_SEARCH_RINGS: i32 = 4;

/// Housing reviews of unhappy households in one calendar day (`CIV-03`) and what came of them. A
/// log's figures only: not saved, a loaded city counts from zero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UnhappyReviews {
    /// Searches for a home with less smoke and noise, and for one nearer to work.
    pub searches: [u32; 2],
    /// Families each kind of search moved.
    pub moved: [u32; 2],
}

/// Outcomes of housing requests, counted over one hour of the queue or one whole pass.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct HousingResolutionDiagnostics {
    queue: QueueStats,
    rehoused: u32,
    checked_households: u32,
    housed_households: u32,
    unhoused_start_households: u32,
    stay_passed: u32,
    stay_failed: u32,
    waiting_for_eviction: u32,
    relocated_unhoused: u32,
    relocated_failed_stay: u32,
    relocated_upgrade: u32,
    evicted: u32,
    still_unhoused: u32,
    // Time of the hour's slots together and of the slowest, taken with `economy_phases` on.
    service_ms: f64,
    slowest_ms: f64,
}

impl HousingResolutionDiagnostics {
    fn log(&self, scope: &str) {
        debug_log!(
            "economy",
            "household housing resolution: scope={} {} rehoused={} checked={} housed={} \
             unhoused_start={} stay_ok={} stay_failed={} waiting={} relocated_unhoused={} \
             relocated_failed_stay={} relocated_upgrade={} evicted={} still_unhoused={} \
             service_ms={:.3} slowest_slot_ms={:.3}",
            scope,
            self.queue,
            self.rehoused,
            self.checked_households,
            self.housed_households,
            self.unhoused_start_households,
            self.stay_passed,
            self.stay_failed,
            self.waiting_for_eviction,
            self.relocated_unhoused,
            self.relocated_failed_stay,
            self.relocated_upgrade,
            self.evicted,
            self.still_unhoused,
            self.service_ms,
            self.slowest_ms,
        );
    }
}

fn max_chunk_ring(bounds: ChunkBounds, origin_chunk: (i32, i32)) -> i32 {
    let (min_chunk, max_chunk) = bounds;
    [
        (origin_chunk.0 - min_chunk.0).abs(),
        (origin_chunk.1 - min_chunk.1).abs(),
        (origin_chunk.0 - max_chunk.0).abs(),
        (origin_chunk.1 - max_chunk.1).abs(),
    ]
    .into_iter()
    .max()
    .unwrap_or(0)
}

fn squared_distance_to_building(origin_x: f32, origin_y: f32, building: &Building) -> f32 {
    let dx = building.center_x - origin_x;
    let dy = building.center_y - origin_y;
    dx * dx + dy * dy
}

// Whether a household living in `current_home` may move into listed home `building_idx`: a
// place left in a different, operational home not about to be redeveloped. O(1).
fn home_is_available(
    allocator: &BuildingAllocator,
    building_idx: usize,
    current_home: Option<usize>,
) -> bool {
    Some(building_idx) != current_home
        && allocator.buildings.get(building_idx).is_some_and(|home| {
            !home.broken
                && !home.economy_broken
                && !home.is_deserted
                && !home.is_under_construction()
                && !home.pending_redevelopment
                && allocator.household_capacity(building_idx) > home.occupancy
        })
}

// The available listed home of `level` nearest `(origin_x, origin_y)`, ties to the lower
// building ID, of those `accepts` takes with their squared distance; it is asked only for a home
// nearer than the best so far. Scans at most `rings` 512 m chunk rings outward and stops once no
// unscanned ring can hold a closer home. O(scanned chunks + their homes).
fn nearest_home_in_level(
    allocator: &BuildingAllocator,
    level: u8,
    origin_x: f32,
    origin_y: f32,
    current_home: Option<usize>,
    rings: i32,
    accepts: impl Fn(&Building, f32) -> bool,
) -> Option<usize> {
    let (by_chunk, bounds) = allocator.rehousing_homes_by_chunk(level)?;
    let origin_chunk = chunk_for_point(origin_x, origin_y);
    let max_ring = max_chunk_ring(bounds, origin_chunk).min(rings);
    let mut best: Option<(f32, usize)> = None;
    for ring in 0..=max_ring {
        scan_ring_chunks(origin_chunk, ring, |chunk| {
            let Some(homes) = by_chunk.get(&chunk) else {
                return;
            };
            for &building_idx in homes {
                if !home_is_available(allocator, building_idx, current_home) {
                    continue;
                }
                let home = &allocator.buildings[building_idx];
                let distance = squared_distance_to_building(origin_x, origin_y, home);
                if best.is_none_or(|(best_distance, best_building)| {
                    distance
                        .total_cmp(&best_distance)
                        .then(building_idx.cmp(&best_building))
                        .is_lt()
                }) && accepts(home, distance)
                {
                    best = Some((distance, building_idx));
                }
            }
        });
        if let Some((best_distance, _)) = best
            && (ring == max_ring
                || best_distance
                    < min_possible_ring_distance_sq(origin_x, origin_y, origin_chunk, ring + 1))
        {
            break;
        }
    }
    best.map(|(_, building_idx)| building_idx)
}

// The home `household`, holding `reserve_days` of reserves, moves to: the highest level it
// qualifies for by reserves and income (`ECON-40`), above `minimum_level_exclusive` when given;
// in that level the available home nearest `current_home` or, without a home, the lowest
// building ID. Reads the live vacancy lists, which the move itself then updates. O(levels ×
// (scanned chunks + their homes)).
fn affordable_home(
    household: &Household,
    reserve_days: f32,
    terms: &HomeLevelTerms<'_>,
    allocator: &BuildingAllocator,
    current_home: Option<usize>,
    minimum_level_exclusive: Option<u8>,
) -> Option<usize> {
    let current_center = current_home
        .and_then(|building_idx| allocator.buildings.get(building_idx))
        .map(|building| (building.center_x, building.center_y));
    for level in allocator.rehousing_levels_desc() {
        if minimum_level_exclusive.is_some_and(|minimum_level| level <= minimum_level) {
            break;
        }
        if !terms.qualifies(household, reserve_days, level) {
            continue;
        }
        let home = match current_center {
            Some((origin_x, origin_y)) => {
                nearest_home_in_level(
                    allocator,
                    level,
                    origin_x,
                    origin_y,
                    current_home,
                    i32::MAX,
                    |_, _| true,
                )
            }
            None => allocator
                .rehousing_homes(level)
                .find(|&building_idx| home_is_available(allocator, building_idx, current_home)),
        };
        if home.is_some() {
            return home;
        }
    }
    None
}

impl HouseholdSystem {
    /// One slot of the `housing requests` queue (`SIM-02-J`): up to `quota` requests from the
    /// queued rehousings and housing reviews, oldest first by queue slot and household. A
    /// request whose household left is dropped. Returns the requests taken. O(1) with nothing queued; each
    /// request costs a vacancy search, O(levels × (scanned chunks + their homes)), and moves its
    /// members, after a stale vacancy index's rebuild. `fiscal` prices the income test of a
    /// home level (`ECON-40`), its essentials once per call; `air` is what an unhappy household
    /// moves away from (`CIV-03`).
    pub fn serve_housing_requests(
        &mut self,
        quota: usize,
        agents: &mut AgentSystem,
        allocator: &mut BuildingAllocator,
        fiscal: &CityFiscalPolicy,
        air: CityAir<'_>,
    ) -> usize {
        if self.rehousing.is_empty() && self.housing_reviews.is_empty() {
            return 0;
        }
        let timing = Channel::EconomyPhases.enabled().then(std::time::Instant::now);
        let catalog = load_runtime_economy_catalog()
            .unwrap_or_else(|err| panic!("could not load built-in runtime economy catalog: {err}"));
        let tuning = load_runtime_economy_tuning()
            .unwrap_or_else(|err| panic!("could not load built-in economy runtime tuning: {err}"));
        let terms = HomeLevelTerms::new(&catalog, &tuning, fiscal);
        // A stale index is rebuilt by its first reader, wherever that is (`SIM-02`).
        if allocator.dirty_index {
            allocator.rebuild_zone_index();
        }
        // Agents a loader or tool appended directly join their lists before housing walks them.
        agents.register_appended_household_members();
        let mut diagnostics = self.housing_diagnostics;
        let mut served = 0;
        while served < quota {
            // Both queues oldest first, merged by queue slot and household; a rehousing goes
            // before a review queued in the same slot by the same household.
            let rehousing_first = match (self.rehousing.front(), self.housing_reviews.front()) {
                (Some(rehousing), Some(review)) => rehousing <= review,
                (rehousing, _) => rehousing.is_some(),
            };
            if rehousing_first && let Some((_, handle)) = self.rehousing.pop() {
                if let Some(household_id) = self.handles.resolve(handle)
                    && self.rehouse_household(
                        household_id,
                        &catalog,
                        &tuning,
                        &terms,
                        agents,
                        allocator,
                    )
                {
                    diagnostics.rehoused = diagnostics.rehoused.saturating_add(1);
                }
            } else if let Some((_, handle)) = self.housing_reviews.pop() {
                if let Some(household_id) = self.handles.resolve(handle) {
                    self.review_household_housing(
                        household_id,
                        &catalog,
                        &tuning,
                        &terms,
                        air,
                        agents,
                        allocator,
                        &mut diagnostics,
                    );
                }
            } else {
                break;
            }
            served += 1;
        }
        diagnostics
            .queue
            .record_slot(served, self.rehousing.len() + self.housing_reviews.len());
        if let Some(start) = timing {
            let ms = start.elapsed().as_secs_f64() * 1_000.0;
            diagnostics.service_ms += ms;
            diagnostics.slowest_ms = diagnostics.slowest_ms.max(ms);
        }
        self.housing_diagnostics = diagnostics;
        served
    }

    /// Logs and resets the hour's housing outcomes, at the hour's last slot.
    pub(super) fn close_housing_hour(&mut self) {
        let diagnostics = std::mem::take(&mut self.housing_diagnostics);
        if diagnostics.queue.taken > 0 {
            diagnostics.log("hour");
        }
    }

    // Moves unhoused household `household_id` into the highest-level vacancy its reserves and
    // income afford, lowest building ID first. Returns whether it moved. O(levels + log V +
    // members).
    fn rehouse_household(
        &mut self,
        household_id: usize,
        catalog: &RuntimeEconomyCatalog,
        tuning: &RuntimeEconomyTuning,
        terms: &HomeLevelTerms<'_>,
        agents: &mut AgentSystem,
        allocator: &mut BuildingAllocator,
    ) -> bool {
        let household = &self.households[household_id];
        if household.member_count == 0
            || !household_has_independent_member(household)
            || household_is_housed(household, allocator)
        {
            return false;
        }
        let reserves = household_reserve_days(catalog, tuning, household);
        let old_home = household.home_building_id;
        let Some(home) =
            allocator.first_rehousing_vacancy(|level| terms.qualifies(household, reserves, level))
        else {
            return false;
        };
        if old_home < allocator.buildings.len() {
            allocator.release_vacancy(old_home);
        }
        self.occupy_household_home(household_id, old_home, home, agents, allocator);
        true
    }

    /// Rehouses every unhoused household at once, in household order, as the hourly pass did
    /// before the `housing requests` queue. The common fully housed case moves nobody.
    #[cfg(test)]
    pub(super) fn rehouse_unhoused_before_growth(
        &mut self,
        agents: &mut AgentSystem,
        allocator: &mut BuildingAllocator,
    ) {
        if allocator.dirty_index {
            allocator.rebuild_zone_index();
        }
        let catalog = load_runtime_economy_catalog()
            .unwrap_or_else(|err| panic!("could not load built-in runtime economy catalog: {err}"));
        let tuning = load_runtime_economy_tuning()
            .unwrap_or_else(|err| panic!("could not load built-in economy runtime tuning: {err}"));
        let fiscal = CityFiscalPolicy::from_runtime_tuning(&tuning);
        let terms = HomeLevelTerms::new(&catalog, &tuning, &fiscal);
        for household_id in 0..self.households.len() {
            self.rehouse_household(household_id, &catalog, &tuning, &terms, agents, allocator);
        }
    }

    /// [`Self::resolve_household_housing_in`] in a city without smoke or noise.
    #[cfg(test)]
    pub(super) fn resolve_household_housing(
        &mut self,
        agents: &mut AgentSystem,
        allocator: &mut BuildingAllocator,
    ) {
        let air = super::happiness_fixtures::Air::clear();
        self.resolve_household_housing_in(air.view(), agents, allocator);
    }

    /// Housing affordability, relocation and eviction of every household at once, as their
    /// daily phases would queue them.
    #[cfg(test)]
    pub(super) fn resolve_household_housing_in(
        &mut self,
        air: CityAir<'_>,
        agents: &mut AgentSystem,
        allocator: &mut BuildingAllocator,
    ) {
        let catalog = load_runtime_economy_catalog()
            .unwrap_or_else(|err| panic!("could not load built-in runtime economy catalog: {err}"));
        let config = load_runtime_economy_tuning()
            .unwrap_or_else(|err| panic!("could not load built-in economy runtime tuning: {err}"));
        if allocator.dirty_index {
            allocator.rebuild_zone_index();
        }
        let fiscal = CityFiscalPolicy::from_runtime_tuning(&config);
        let terms = HomeLevelTerms::new(&catalog, &config, &fiscal);
        let mut diagnostics = HousingResolutionDiagnostics::default();
        for household_id in 0..self.households.len() {
            self.review_household_housing(
                household_id,
                &catalog,
                &config,
                &terms,
                air,
                agents,
                allocator,
                &mut diagnostics,
            );
        }
        diagnostics.log("pass");
    }

    // Household `household_id`'s housing review: an unhoused household takes the best home it
    // can afford; a housed one stays, moves to a happier home, upgrades to a higher level nearby,
    // or after failing its stay reserve long enough relocates nearby or is evicted. The vacancy
    // index is current.
    #[allow(clippy::too_many_arguments)]
    fn review_household_housing(
        &mut self,
        household_id: usize,
        catalog: &RuntimeEconomyCatalog,
        config: &RuntimeEconomyTuning,
        terms: &HomeLevelTerms<'_>,
        air: CityAir<'_>,
        agents: &mut AgentSystem,
        allocator: &mut BuildingAllocator,
        diagnostics: &mut HousingResolutionDiagnostics,
    ) {
        let household = &self.households[household_id];
        if household.member_count == 0 {
            return;
        }
        diagnostics.checked_households = diagnostics.checked_households.saturating_add(1);

        if !household_has_independent_member(household) {
            let current_home = household.home_building_id;
            diagnostics.unhoused_start_households =
                diagnostics.unhoused_start_households.saturating_add(1);
            if current_home < allocator.buildings.len() {
                self.evict_household(household_id, current_home, agents, allocator);
                diagnostics.evicted = diagnostics.evicted.saturating_add(1);
            }
            self.households[household_id].unhoused_days_elapsed = self.households[household_id]
                .unhoused_days_elapsed
                .saturating_add(1);
            diagnostics.still_unhoused = diagnostics.still_unhoused.saturating_add(1);
            return;
        }

        let reserve_days = household_reserve_days(catalog, config, household);
        let current_home = household.home_building_id;
        let is_housed = household_is_housed(household, allocator);

        if !is_housed {
            diagnostics.unhoused_start_households =
                diagnostics.unhoused_start_households.saturating_add(1);
            self.households[household_id].stay_failure_days = 0;
            if let Some(target_home) = affordable_home(
                &self.households[household_id],
                reserve_days,
                terms,
                allocator,
                None,
                None,
            ) {
                self.relocate_household(household_id, current_home, target_home, agents, allocator);
                diagnostics.relocated_unhoused = diagnostics.relocated_unhoused.saturating_add(1);
            } else {
                self.households[household_id].unhoused_days_elapsed = self.households[household_id]
                    .unhoused_days_elapsed
                    .saturating_add(1);
                diagnostics.still_unhoused = diagnostics.still_unhoused.saturating_add(1);
            }
            return;
        }
        diagnostics.housed_households = diagnostics.housed_households.saturating_add(1);
        self.households[household_id].unhoused_days_elapsed = 0;

        let current_level = allocator.buildings[current_home].level;
        let stay_threshold = level_tuning_value(
            &config.households.residential_stay_min_reserve_days_by_level,
            current_level,
        );

        if reserve_days >= stay_threshold {
            diagnostics.stay_passed = diagnostics.stay_passed.saturating_add(1);
            self.households[household_id].stay_failure_days = 0;
            if let Some(happier_home) =
                self.happier_home(household_id, reserve_days, config, terms, air, agents, allocator)
            {
                self.relocate_household(household_id, current_home, happier_home, agents, allocator);
                return;
            }
            // The family of a one-home building stays: its home rises in place (`ECON-52`).
            if allocator.families_move_up_from(current_home)
                && let Some(target_home) = affordable_home(
                    &self.households[household_id],
                    reserve_days,
                    terms,
                    allocator,
                    Some(current_home),
                    Some(current_level),
                )
            {
                self.relocate_household(household_id, current_home, target_home, agents, allocator);
                diagnostics.relocated_upgrade = diagnostics.relocated_upgrade.saturating_add(1);
            }
            return;
        }

        diagnostics.stay_failed = diagnostics.stay_failed.saturating_add(1);
        self.households[household_id].stay_failure_days = self.households[household_id]
            .stay_failure_days
            .saturating_add(1);
        if self.households[household_id].stay_failure_days
            < config.households.stay_failure_days_before_eviction
        {
            diagnostics.waiting_for_eviction = diagnostics.waiting_for_eviction.saturating_add(1);
            return;
        }

        if let Some(target_home) = affordable_home(
            &self.households[household_id],
            reserve_days,
            terms,
            allocator,
            Some(current_home),
            None,
        ) {
            self.relocate_household(household_id, current_home, target_home, agents, allocator);
            diagnostics.relocated_failed_stay = diagnostics.relocated_failed_stay.saturating_add(1);
        } else {
            self.evict_household(household_id, current_home, agents, allocator);
            diagnostics.evicted = diagnostics.evicted.saturating_add(1);
        }
    }

    // The home household `household_id`, housed and with `reserve_days` of reserves, leaves its
    // own for because it is unhappy (`CIV-03`, `docs/happiness.md`). When the smoke and noise at
    // its home cost it enough, the nearest one with so much less of them; else, when its trip to
    // work does, one less than half as far from that workplace and with no more of them. As in
    // `affordable_home`, the highest level it qualifies for with such a home comes first. O(1) for
    // a household that is not unhappy, else O(members + the homes of 81 chunks), two grid reads a
    // home, no allocation.
    #[allow(clippy::too_many_arguments)]
    fn happier_home(
        &mut self,
        household_id: usize,
        reserve_days: f32,
        config: &RuntimeEconomyTuning,
        terms: &HomeLevelTerms<'_>,
        air: CityAir<'_>,
        agents: &AgentSystem,
        allocator: &BuildingAllocator,
    ) -> Option<usize> {
        let tuning = &config.happiness;
        let household = &self.households[household_id];
        if household.happiness.score >= tuning.seeks_home_under {
            return None;
        }
        let current_home = household.home_building_id;
        let home = &allocator.buildings[current_home];
        let cost = |building: &Building| smoke_and_noise_cost(air.at(building), tuning);
        let own_cost = cost(home);
        let for_work = own_cost < tuning.seeks_home_gain;
        let (from, most_cost, within_sq) = if for_work {
            let (minutes, work) = longest_trip(household_id, agents)?;
            if -i32::from(trip_of(Some(minutes), tuning).points) < tuning.seeks_work_cost {
                return None;
            }
            let work = allocator.buildings.get(work)?;
            let distance = squared_distance_to_building(work.center_x, work.center_y, home);
            (work, own_cost, distance / 4.0)
        } else {
            (home, own_cost - tuning.seeks_home_gain, f32::INFINITY)
        };
        let found = (allocator.rehousing_levels_desc())
            .filter(|&level| terms.qualifies(household, reserve_days, level))
            .find_map(|level| {
                nearest_home_in_level(
                    allocator,
                    level,
                    from.center_x,
                    from.center_y,
                    Some(current_home),
                    UNHAPPY_SEARCH_RINGS,
                    |other, distance| distance < within_sq && cost(other) <= most_cost,
                )
            });
        self.unhappy_reviews_day.searches[usize::from(for_work)] += 1;
        self.unhappy_reviews_day.moved[usize::from(for_work)] += u32::from(found.is_some());
        found
    }

    fn relocate_household(
        &mut self,
        household_id: usize,
        old_home: usize,
        new_home: usize,
        agents: &mut AgentSystem,
        allocator: &mut BuildingAllocator,
    ) {
        if household_id >= self.households.len() || new_home >= allocator.buildings.len() {
            return;
        }
        if old_home < allocator.buildings.len() {
            allocator.release_vacancy(old_home);
        }
        self.occupy_household_home(household_id, old_home, new_home, agents, allocator);
    }

    fn occupy_household_home(
        &mut self,
        household_id: usize,
        old_home: usize,
        new_home: usize,
        agents: &mut AgentSystem,
        allocator: &mut BuildingAllocator,
    ) {
        // A reserved purchase whose shopper has not left the old home would lose its trip with
        // the move, so it is cancelled and refunded first (`SIM-02-J`).
        if self.shopper_not_left(household_id, old_home, agents) {
            self.cancel_household_replenishment(household_id, agents, allocator);
        }
        allocator.claim_vacancy(new_home);

        self.households[household_id].home_building_id = new_home;
        self.households[household_id].stay_failure_days = 0;
        self.households[household_id].unhoused_days_elapsed = 0;

        let mut agent_idx = agents.first_household_member(household_id);
        while agent_idx != NO_MEMBER {
            agents.give_up_unreached_bed(agent_idx, allocator);
            agents.relocate_household_member_home(
                agent_idx,
                old_home,
                new_home,
                old_home < allocator.buildings.len(),
            );
            agent_idx = agents.next_household_member(agent_idx);
        }
    }

    fn evict_household(
        &mut self,
        household_id: usize,
        old_home: usize,
        agents: &mut AgentSystem,
        allocator: &mut BuildingAllocator,
    ) {
        if household_id >= self.households.len() {
            return;
        }
        self.watch_eviction(household_id);
        if old_home < allocator.buildings.len() {
            allocator.release_vacancy(old_home);
        }

        self.cancel_household_replenishment(household_id, agents, allocator);
        let household = &mut self.households[household_id];
        household.home_building_id = usize::MAX;
        household.stay_failure_days = 0;
        household.unhoused_days_elapsed = 0;

        let mut agent_idx = agents.first_household_member(household_id);
        while agent_idx != NO_MEMBER {
            agents.give_up_unreached_bed(agent_idx, allocator);
            agents.evict_household_member_home(agent_idx, old_home);
            agent_idx = agents.next_household_member(agent_idx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "manual matched release timing for housing chunk bounds"]
    fn benchmark_housing_chunk_bounds() {
        use std::{hint::black_box, time::Instant};
        for ring in [8, 32, 80, 128] {
            let mut samples = Vec::new();
            for _ in 0..11 {
                let start = Instant::now();
                for _ in 0..1_000 {
                    black_box(min_possible_ring_distance_sq(
                        black_box(150.0),
                        black_box(-50.0),
                        black_box((0, -1)),
                        black_box(ring),
                    ));
                }
                samples.push(start.elapsed().as_secs_f64() * 1e6 / 1_000.0);
            }
            samples.sort_by(f64::total_cmp);
            println!(
                "housing_chunk_bounds ring={ring} median_us={:.3}",
                samples[5]
            );
        }
    }
}
