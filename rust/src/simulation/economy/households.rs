// SPDX-License-Identifier: GPL-3.0-or-later

//! Household storage, settlement, and shared household economy helpers.

pub(crate) mod admission;
mod aging;
mod benefits;
mod building_economy;
mod closing_cause;
mod business_services;
mod candidate_visits;
mod census;
mod data;
mod destinations;
mod electricity;
mod employment;
mod enrolment;
pub(crate) mod food_aid;
mod food_aid_card;
mod food_aid_count;
pub(crate) mod food_aid_line;
mod home_level;
mod job_board;
mod job_targets;
mod membership;
mod metrics;
mod move_out;
mod population;
mod relocation;
mod removal;
mod replenishment;
mod requests;
mod schooling;
mod service_sales;
mod service_visits;
mod settlement;
#[cfg(test)]
mod tests;
mod tick;
mod worker_shopping;

pub(crate) use employment::WorkplaceCommute;
pub(crate) use admission::QueuedAdmission;
pub(crate) use building_economy::{produce_building_hour, refresh_activity_floor};
pub(crate) use closing_cause::{ClosingCause, closing_cause};
#[cfg(test)]
pub(crate) use data::{BirthTotals, CityDayTotals, MoveOutTotals};
pub(crate) use data::{
    DailyPowerSettlementSummary, HouseholdBuildingUndo, PendingHouseholdArrivals,
};
pub use data::{Household, HouseholdSystem};
#[cfg(test)]
pub(crate) use food_aid_card::{FoodAidCard, FoodAidState};
pub(crate) use destinations::{
    DestinationRoll, SavedDestination, SavedDestinationRoll, SavedDestinationSweep,
};
pub(crate) use electricity::ElectricityProfiles;
pub(crate) use enrolment::{attend_school, school_has_staff};
pub(crate) use employment::{WORKPLACE_QUOTE_PASSES, WagePayment};
#[cfg(test)]
pub(crate) use employment::job_search_work;
pub(crate) use home_level::{
    ALL_INCOME_LEVELS, HomeLevelTerms, home_level_index, income_allows_level,
};
pub(crate) use job_targets::TARGET_SEARCHES_PER_SLOT;
pub(crate) use job_board::{JobBoardRoll, SavedJobBoard, SavedJobBoardSweep};
pub(crate) use metrics::HouseholdEssentials;
pub(crate) use population::household_ages;
pub(crate) use schooling::{LabourBySchooling, filled_jobs_by_level};
pub(crate) use removal::HouseholdExitPolicy;
pub use replenishment::{
    REPLENISHMENT_COOLDOWN, REPLENISHMENT_FAILED_TERMINAL, REPLENISHMENT_FULFILLED,
    REPLENISHMENT_NEEDS, REPLENISHMENT_SHOPPING_RETURNING, REPLENISHMENT_SHOPPING_TO_STORE,
    REPLENISHMENT_STABLE, REPLENISHMENT_WAITING_FOR_SHOPPER,
};

#[cfg(test)]
pub(crate) use membership::assert_worker_counts_match_assignments;
#[cfg(test)]
pub(crate) use metrics::{
    applicant_workers, candidate_immigrant_household_size_from_flat_size,
    commercial_activity_signal_for_city, household_daily_utility_allowance,
};

pub(crate) use metrics::{
    CommercialActivitySums, CommercialActivityTerms, ConsumerBudgetTerms,
    OPERATIONAL_HOURS_PER_DAY, ServiceFunding, ServiceFundingBasis,
    active_worker_capacity_for_profile_with_floor_scale,
    affordable_consumer_residents, applicant_offer, applicant_offer_limit,
    applicant_places, building_inventory_fill_ratio,
    building_operation_factors, building_staffing_ratio, building_total_output_inventory,
    candidate_immigrant_household_size_for_vacancy, commercial_activity_floor,
    commercial_activity_sums_for_city,
    consume_hourly_production_inputs, consumer_basket_cost, effective_service_funding,
    funded_input_demand_scale, household_is_housed,
    household_reserve_days, industrial_input_coverage_factor, industrial_output_headroom_factor,
    level_tuning_value, local_utility_service_costs, operation_crew, service_need_units_per_day,
    output_area_scale_for_building, physical_worker_capacity_for_profile, sales_store_crew,
    saleable_output_stock,
    scaled_input_inventory_targets_for_building, scaled_output_buffer_capacity_units_for_building,
    scaled_output_units_per_day_for_building, service_funded_worker_capacity,
    visit_consumer_budgets_in, write_service_funding_by_building,
};
#[cfg(test)]
pub(crate) use metrics::load_staffed_positions;
