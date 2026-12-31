// SPDX-License-Identifier: GPL-3.0-or-later

//! Household storage, settlement, and shared household economy helpers.

pub mod admission;
mod aging;
mod benefits;
mod building_economy;
mod closing_cause;
mod business_services;
mod candidate_visits;
mod care;
mod care_card;
mod census;
mod cut_off_jobs;
mod data;
mod destinations;
mod electricity;
mod employment;
mod enrolment;
pub mod food_aid;
mod food_aid_card;
mod food_aid_count;
pub(crate) mod food_aid_line;
pub mod happiness;
#[cfg(test)]
pub(crate) mod happiness_fixtures;
mod home_level;
mod illness;
mod job_board;
mod job_targets;
mod membership;
mod metrics;
mod move_out;
mod places;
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
pub use admission::QueuedAdmission;
pub use building_economy::{produce_building_hour, refresh_activity_floor};
pub use care_card::{CareState, HospitalState};
#[cfg(any(test, feature = "test-support"))]
pub use care_card::HospitalCard;
pub use closing_cause::{ClosingCause, closing_cause};
pub use cut_off_jobs::CutOffJobs;
#[cfg(any(test, feature = "test-support"))]
pub use data::{BirthTotals, CityDayTotals, MoveOutTotals};
pub use relocation::UnhappyReviews;
pub use data::HouseholdBuildingUndo;
pub(crate) use data::{DailyPowerSettlementSummary, PendingHouseholdArrivals};
pub use data::{Household, HouseholdSystem};
#[cfg(any(test, feature = "test-support"))]
pub use food_aid_card::{FoodAidCard, FoodAidState};
pub(crate) use destinations::{
    DestinationRoll, SavedDestination, SavedDestinationRoll, SavedDestinationSweep,
};
pub use electricity::ElectricityProfiles;
pub use enrolment::{attend_school, school_has_staff};
pub use employment::WagePayment;
pub(crate) use employment::WORKPLACE_QUOTE_PASSES;
#[cfg(any(test, feature = "test-support"))]
pub use employment::job_search_work;
pub use home_level::HomeLevelTerms;
pub(crate) use home_level::{ALL_INCOME_LEVELS, home_level_index, income_allows_level};
pub use job_targets::TARGET_SEARCHES_PER_SLOT;
pub use job_board::JobBoardRoll;
pub(crate) use job_board::{SavedJobBoard, SavedJobBoardSweep};
pub(crate) use metrics::HouseholdEssentials;
pub use population::household_ages;
pub use schooling::{LabourBySchooling, filled_jobs_by_level};
pub(crate) use removal::HouseholdExitPolicy;
pub use replenishment::{
    REPLENISHMENT_COOLDOWN, REPLENISHMENT_FAILED_TERMINAL, REPLENISHMENT_FULFILLED,
    REPLENISHMENT_NEEDS, REPLENISHMENT_SHOPPING_RETURNING, REPLENISHMENT_SHOPPING_TO_STORE,
    REPLENISHMENT_STABLE, REPLENISHMENT_WAITING_FOR_SHOPPER,
};

#[cfg(any(test, feature = "test-support"))]
pub use membership::assert_worker_counts_match_assignments;
#[cfg(any(test, feature = "test-support"))]
pub use metrics::applicant_workers;
#[cfg(test)]
pub(crate) use metrics::{
    candidate_immigrant_household_size_from_flat_size, commercial_activity_signal_for_city,
    household_daily_utility_allowance,
};

pub use metrics::{
    ServiceFunding, ServiceFundingBasis, active_worker_capacity_for_profile_with_floor_scale,
    applicant_places, building_inventory_fill_ratio, building_operation_factors,
    building_total_output_inventory, effective_service_funding, household_is_housed,
    household_reserve_days, local_utility_service_costs, positions_for_people_served,
    scaled_output_buffer_capacity_units_for_building, scaled_output_units_per_day_for_building,
    service_funded_worker_capacity, write_service_funding_by_building,
};
#[cfg(test)]
pub(crate) use metrics::candidate_immigrant_household_size_for_vacancy;
pub(crate) use metrics::{
    CommercialActivitySums, CommercialActivityTerms, ConsumerBudgetTerms,
    affordable_consumer_residents, applicant_offer, applicant_offer_limit, building_staffing_ratio,
    commercial_activity_floor,
    commercial_activity_sums_for_city, consumer_basket_cost,
    funded_input_demand_scale, industrial_input_coverage_factor, industrial_output_headroom_factor,
    level_tuning_value, operation_crew, output_area_scale_for_building,
    physical_worker_capacity_for_profile, saleable_output_stock, sales_store_crew,
    scaled_input_inventory_targets_for_building, service_need_units_per_day,
    visit_consumer_budgets_in,
};
#[cfg(test)]
pub(crate) use metrics::load_staffed_positions;
