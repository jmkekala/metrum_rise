// SPDX-License-Identifier: GPL-3.0-or-later

//! The household request queues (`SIM-02-J`, `docs/simulation.md#request-queues`).
//!
//! Households queue requests at their phases and these systems serve the oldest a few per
//! slot, after the cell-lot and freight queues: `housing requests` rehouses households without
//! a usable home and serves the housing reviews of their daily phases, oldest first, then grown
//! children moving out; `restock
//! requests` reserves purchases and `visit requests` plans visible service visits against the
//! rolling `household destinations` index; `job requests` runs agents' job searches against
//! the hour's job board. A shopper reserved at home leaves near its household's slot of the hour
//! ahead (`spread_slot`), in the least busy minute nearby (`MinuteLeveler`), and one reserved at
//! work at its shift end, the slot it would have left for home (`ECON-38`); one bound for a church in
//! the morning near the slot that brings it there before the hand-out (`ECON-62`); a visitor, paced by the
//! visit credit, leaves at the next slot.

use super::schedule::slot_calendar;
use super::state::SimCore;
use super::trips::TripEvent;
use crate::simulation::core::scheduler::spread_slot;
use crate::simulation::economy::households::TARGET_SEARCHES_PER_SLOT;
use crate::simulation::economy::households::food_aid::RestockTerms;
use crate::simulation::economy::households::happiness::CityAir;

impl SimCore {
    /// One slot of the `housing requests` queue: up to `quota` rehousings and housing reviews,
    /// then, with what they leave of it, grown children moving out (`ECON-69`), who walk the
    /// vacancies from the hour's applicant seed as its arrivals do. O(1) with nothing queued; see
    /// `HouseholdSystem::serve_housing_requests` and `HouseholdSystem::serve_move_outs`.
    pub(super) fn serve_housing_request_queue(&mut self, slot: u64, quota: usize) {
        let served = self.households.serve_housing_requests(
            quota,
            &mut self.agents,
            &mut self.allocator,
            &self.fiscal_policy,
            CityAir { config: &self.config, smoke: &self.pollution, noise: &self.noise },
        );
        let (day, minute) = slot_calendar(slot);
        self.households.serve_move_outs(
            quota.saturating_sub(served),
            day as usize * 24 + usize::from(minute / 60),
            &mut self.agents,
            &mut self.allocator,
            &self.parking,
            &self.fiscal_policy,
        );
    }

    /// One slot of the `restock requests` queue: plans up to `quota` restocks, then schedules
    /// each reserved shopper's departure. O(1) with nothing queued; see
    /// `HouseholdSystem::serve_restock_requests`.
    pub(super) fn serve_restock_request_queue(&mut self, slot: u64, quota: usize) {
        self.households.serve_restock_requests(
            slot,
            quota,
            &mut self.agents,
            &mut self.allocator,
            &self.transit_network,
            &self.region_graph,
            RestockTerms {
                household_vat_rate: self.fiscal_policy.household_vat_rate,
                food_aid_days: self.fiscal_policy.food_aid_days,
                funded: self.treasury.balance > 0.0,
            },
            Some(&self.parking),
        );
        let mut shoppers = std::mem::take(&mut self.households.held_shoppers);
        for (household, morning) in shoppers.drain(..) {
            let shift_end = self.households.worker_departure_slot(
                slot,
                household,
                &self.agents,
                &self.allocator,
            );
            let departure = shift_end.unwrap_or_else(|| {
                self.households
                    .shopper_departures
                    .place(slot, morning.unwrap_or_else(|| spread_slot(slot, household.to_bits())))
            });
            self.schedule_trip(departure, TripEvent::ShopperDeparture { household });
        }
        self.households.held_shoppers = shoppers;
    }

    /// One slot of the `visit requests` queue: its visit credit, and a visit when a whole one
    /// has built up; the visitor leaves at the next slot. O(1) without a visit.
    pub(super) fn serve_visit_request_queue(&mut self, slot: u64) {
        self.households.serve_visit_requests(
            slot,
            &mut self.agents,
            &mut self.allocator,
            &self.transit_network,
            &self.region_graph,
            Some(&self.parking),
        );
        let mut visitors = std::mem::take(&mut self.households.held_visitors);
        for visitor in visitors.drain(..) {
            self.schedule_trip(slot + 1, TripEvent::VisitDeparture { visitor });
        }
        self.households.held_visitors = visitors;
    }

    /// One slot of the `job requests` queue: up to `quota` job searches. O(1) with nothing
    /// queued; see `HouseholdSystem::serve_job_requests`.
    pub(super) fn serve_job_request_queue(&mut self, slot: u64, quota: usize) {
        let (_, minute_of_day) = super::schedule::slot_calendar(slot);
        self.households.serve_job_requests(
            slot,
            quota,
            &mut self.agents,
            &mut self.allocator,
            &self.transit_network,
            &self.region_graph,
            minute_of_day,
            Some(&self.parking),
            &self.fiscal_policy,
        );
    }

    /// Slot `slot`'s chunk of the rolling job board, and the slot's share of the route searches
    /// its workplaces' commutes need (`PERF-47`).
    pub(super) fn advance_job_board(&mut self, slot: u64) {
        self.allocator
            .building_handles
            .register_appended(self.allocator.buildings.len());
        self.households.advance_job_board(slot, &self.allocator);
        if (slot + 1).is_multiple_of(crate::simulation::core::scheduler::SLOTS_PER_HOUR) {
            self.count_cut_off_jobs();
        }
        self.prepare_job_targets(TARGET_SEARCHES_PER_SLOT);
    }

    /// Counts the open jobs without a way on foot to them, for the city's phone (`UI-26`).
    /// O((households + members of the jobless ones)/p + open workplaces).
    pub(crate) fn count_cut_off_jobs(&mut self) {
        self.agents.register_appended_household_members();
        self.households.count_cut_off_jobs(
            &self.agents,
            &self.allocator,
            &self.transit_network,
            &self.region_graph,
            &self.parking,
            self.demand.runtime_catalog(),
        );
    }

    /// Up to `limit` of the route searches the job boards' workplaces still miss; see
    /// `HouseholdSystem::prepare_job_targets`.
    pub(in crate::nodes::sim) fn prepare_job_targets(&mut self, limit: usize) {
        let searches = self.households.prepare_job_targets(
            limit,
            &self.allocator,
            &self.transit_network,
            &self.region_graph,
            Some(&self.parking),
        );
        self.agents
            .pathfind_count
            .fetch_add(searches as u32, std::sync::atomic::Ordering::Relaxed);
    }

    /// Slot `slot`'s chunk of the rolling household destination index.
    pub(super) fn advance_household_destinations(&mut self, slot: u64) {
        self.allocator
            .building_handles
            .register_appended(self.allocator.buildings.len());
        self.households.advance_destination_sweep(
            slot,
            &self.allocator,
            &self.transit_network,
            &self.region_graph,
            Some(&self.parking),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nodes::sim::core::schedule::SimEvent;
    use crate::simulation::core::config::WorldConfig;
    use crate::simulation::core::handles::Handle;
    use crate::simulation::core::scheduler::{SLOTS_PER_HOUR, SLOTS_PER_MINUTE};

    #[test]
    fn reserved_shoppers_leave_within_the_hour_ahead_levelled_per_minute() {
        let mut core = SimCore::new(WorldConfig::new(512.0, 512.0, 40.0, 10.0));
        let start = core.events.next_slot();
        // Shoppers reserved over a few slots, as the queue would hold them.
        for (slot, households) in [(start, 0..40), (start + 3, 40..80), (start + 7, 80..120)] {
            core.households
                .held_shoppers
                .extend(households.map(|index| (Handle::from_parts(index, 0), None)));
            core.serve_restock_request_queue(slot, 16);
            assert!(core.households.held_shoppers.is_empty());
        }
        let mut per_minute = [0_u32; 128];
        for timed in core.events.pending() {
            let SimEvent::Trip(TripEvent::ShopperDeparture { .. }) = timed.event else {
                panic!("only shopper departures were scheduled");
            };
            assert!(
                timed.slot > start
                    && timed.slot <= start + 7 + SLOTS_PER_HOUR + 15 * SLOTS_PER_MINUTE
            );
            per_minute[((timed.slot - start) / SLOTS_PER_MINUTE) as usize] += 1;
        }
        assert_eq!(per_minute.iter().sum::<u32>(), 120);
        assert!(
            per_minute.iter().all(|&count| count <= 120 / 60 + 2),
            "{per_minute:?}"
        );
    }
}
