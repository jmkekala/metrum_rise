// SPDX-License-Identifier: GPL-3.0-or-later

//! Runtime economy tuning validation.

use super::common::{duplicate_ids, validate_range};
use crate::simulation::core::time::validate_day_duration;
use crate::simulation::economy::agents::ages::ELDER_AGE;
use crate::simulation::economy::definitions::runtime::{
    HOME_LEVELS, HappinessRuntimeTuning, MinuteWindow, OperationalClockRuntimeTuning, RuntimeEconomyTuning,
};

// The score stays in 0 to 100, a lack never gives points nor does what is good take any, and each
// limit lies above the one before it.
fn validate_happiness(happiness: &HappinessRuntimeTuning) -> Result<(), String> {
    let h = happiness;
    let lacks = [
        h.no_food, h.food_aid, h.savings_low, h.power_unpaid, h.no_work, h.some_without_work,
        h.trip_long, h.trip_very_long, h.store_far, h.no_store, h.no_school_place, h.smoke,
        h.noise, h.no_home, h.garbage_left, h.dirty_streets, h.dead_outside, h.support_missing,
        h.ill_without_care,
    ];
    let goods = [h.savings_good, h.trip_short, h.store_near, h.service_near];
    let limits = [h.savings_good_days, h.power_unpaid_from, h.store_near_m, h.smoke_full];
    if h.start > 100 || h.step_per_day == 0 {
        return Err(
            "runtime_tuning.happiness: start must be at most 100 and step_per_day > 0".to_owned(),
        );
    }
    if lacks.iter().any(|&points| points > 0) || goods.iter().any(|&points| points < 0) {
        return Err(
            "runtime_tuning.happiness: a lack must have points of 0 or less, a good of 0 or more"
                .to_owned(),
        );
    }
    if h.seeks_home_gain <= 0 || h.seeks_work_cost <= 0 {
        return Err(
            "runtime_tuning.happiness: seeks_home_gain and seeks_work_cost must be above 0"
                .to_owned(),
        );
    }
    if !h.newcomer_means.is_sorted() {
        return Err("runtime_tuning.happiness: newcomer_means must rise".to_owned());
    }
    if !h.home_rises_from.is_sorted() || h.home_rises_from[1] > 100 {
        return Err(
            "runtime_tuning.happiness: home_rises_from must be at most 100 and not fall".to_owned()
        );
    }
    if !limits.iter().all(|&limit| limit.is_finite() && limit > 0.0)
        || !(h.store_near_m <= h.store_far_m && h.store_far_m.is_finite())
        || !(0.0 <= h.noise_from && h.noise_from < h.noise_full && h.noise_full.is_finite())
        || !h.trip_minutes.is_sorted()
        || h.dirty_streets_days == 0
    {
        return Err(
            "runtime_tuning.happiness: limits must be finite, above 0 and rising".to_owned()
        );
    }
    Ok(())
}

pub(in crate::simulation::economy::definitions) fn validate_runtime_tuning(
    tuning: &RuntimeEconomyTuning,
) -> Result<(), String> {
    let illness = &tuning.illness;
    // The days share their byte with the mark of a called ambulance (`Agent::ill`).
    if illness.chance.max(illness.elder_chance) > 5_000
        || !(1..=100).contains(&illness.days)
        || illness.ambulance_one_in == 0
    {
        return Err(
            "runtime_tuning.illness: a chance doubles, so it must be at most 5000 in 10000, \
             days above 0 and at most 100, and ambulance_one_in above 0"
                .to_owned(),
        );
    }
    if illness.dies_from_age < ELDER_AGE
        || !(0..=illness.dies_from_age).contains(&illness.dies_years_over)
    {
        return Err(format!(
            "runtime_tuning.illness: only elders die, so dies_from_age must be at least {ELDER_AGE}, \
             and dies_years_over 0 to dies_from_age"
        ));
    }
    let education = &tuning.education;
    if !(education.secondary_wage_factor >= 1.0
        && education.higher_wage_factor >= education.secondary_wage_factor
        && education.higher_wage_factor.is_finite())
    {
        return Err(
            "runtime_tuning.education: a job level's wage factor must be finite, at least 1 and \
             at least the level's below"
                .to_owned(),
        );
    }
    if !education.arrivals.is_valid() {
        return Err("runtime_tuning.education.arrivals must sum to at most 100".to_owned());
    }
    if !tuning.startup_treasury_balance.is_finite() {
        return Err("runtime_tuning.startup_treasury_balance must be finite".to_owned());
    }
    validate_day_duration(tuning.operational_clock.seconds_per_day)
        .map_err(|err| format!("runtime_tuning.operational_clock.seconds_per_day: {err}"))?;
    if tuning.operational_clock.travel_estimate_refresh_minutes == 0 {
        return Err(
            "runtime_tuning.operational_clock.travel_estimate_refresh_minutes must be > 0"
                .to_owned(),
        );
    }
    if tuning
        .operational_clock
        .household_replenishment_check_interval_hours
        == 0
    {
        return Err(
            "runtime_tuning.operational_clock.household_replenishment_check_interval_hours must be > 0"
                .to_owned(),
        );
    }
    if tuning
        .operational_clock
        .household_replenishment_retry_cooldown_hours
        == 0
    {
        return Err(
            "runtime_tuning.operational_clock.household_replenishment_retry_cooldown_hours must be > 0"
                .to_owned(),
        );
    }
    if tuning
        .operational_clock
        .household_replenishment_terminal_failure_count
        == 0
    {
        return Err(
            "runtime_tuning.operational_clock.household_replenishment_terminal_failure_count must be > 0"
                .to_owned(),
        );
    }
    if tuning
        .operational_clock
        .household_shopping_leg_timeout_hours
        == 0
    {
        return Err(
            "runtime_tuning.operational_clock.household_shopping_leg_timeout_hours must be > 0"
                .to_owned(),
        );
    }
    if tuning.operational_clock.shipment_retry_cooldown_hours == 0 {
        return Err(
            "runtime_tuning.operational_clock.shipment_retry_cooldown_hours must be > 0".to_owned(),
        );
    }
    validate_range(
        tuning.logistics.truck_payload_kg,
        f32::EPSILON,
        f32::INFINITY,
        "runtime_tuning.logistics.truck_payload_kg",
    )?;
    validate_range(
        tuning.logistics.combination_payload_kg,
        f32::EPSILON,
        f32::INFINITY,
        "runtime_tuning.logistics.combination_payload_kg",
    )?;
    validate_range(
        tuning.logistics.van_payload_kg,
        0.0,
        tuning.logistics.truck_payload_kg,
        "runtime_tuning.logistics.van_payload_kg",
    )?;
    for (name, value) in [
        (
            "dispatch_fee_currency",
            tuning.logistics.dispatch_fee_currency,
        ),
        (
            "vehicle_hour_cost_currency",
            tuning.logistics.vehicle_hour_cost_currency,
        ),
    ] {
        validate_range(
            value,
            0.0,
            f32::MAX,
            &format!("runtime_tuning.logistics.{name}"),
        )?;
    }
    if tuning.logistics.terminal_failure_attempts == 0 {
        return Err("runtime_tuning.logistics.terminal_failure_attempts must be > 0".to_owned());
    }
    validate_nonempty_u16_level_array(
        &tuning.construction.residential_hours_by_level,
        "runtime_tuning.construction.residential_hours_by_level",
    )?;
    validate_nonempty_u16_level_array(
        &tuning.construction.commercial_hours_by_level,
        "runtime_tuning.construction.commercial_hours_by_level",
    )?;
    validate_nonempty_u16_level_array(
        &tuning.construction.industrial_hours_by_level,
        "runtime_tuning.construction.industrial_hours_by_level",
    )?;
    validate_range(
        tuning.fiscal.income_tax_rate,
        0.0,
        1.0,
        "runtime_tuning.fiscal.income_tax_rate",
    )?;
    validate_range(
        tuning.fiscal.household_vat_rate,
        0.0,
        1.0,
        "runtime_tuning.fiscal.household_vat_rate",
    )?;
    validate_range(
        tuning.fiscal.business_profit_tax_rate,
        0.0,
        1.0,
        "runtime_tuning.fiscal.business_profit_tax_rate",
    )?;
    validate_range(
        tuning.fiscal.residential_property_tax_per_home_per_day,
        0.0,
        f32::INFINITY,
        "runtime_tuning.fiscal.residential_property_tax_per_home_per_day",
    )?;
    validate_range(
        tuning.fiscal.commercial_property_tax_per_building_per_day,
        0.0,
        f32::INFINITY,
        "runtime_tuning.fiscal.commercial_property_tax_per_building_per_day",
    )?;
    validate_range(
        tuning.fiscal.industrial_property_tax_per_building_per_day,
        0.0,
        f32::INFINITY,
        "runtime_tuning.fiscal.industrial_property_tax_per_building_per_day",
    )?;
    validate_range(
        tuning.fiscal.property_tax_level_multiplier,
        1.0,
        f32::INFINITY,
        "runtime_tuning.fiscal.property_tax_level_multiplier",
    )?;
    validate_range(
        tuning.unemployment_daily_benefit_per_member,
        0.0,
        f32::INFINITY,
        "runtime_tuning.unemployment_daily_benefit_per_member",
    )?;
    validate_range(
        tuning.pension_daily_benefit_per_elder,
        0.0,
        f32::INFINITY,
        "runtime_tuning.pension_daily_benefit_per_elder",
    )?;
    validate_range(
        tuning.child_support_daily_benefit_per_child,
        0.0,
        f32::INFINITY,
        "runtime_tuning.child_support_daily_benefit_per_child",
    )?;
    validate_range(
        tuning.food_aid_days as f32,
        0.0,
        crate::simulation::economy::definitions::FOOD_AID_DAYS_MAX,
        "runtime_tuning.food_aid_days",
    )?;
    validate_work_profiles(&tuning.operational_clock)?;
    validate_freight_profiles(&tuning.operational_clock)?;
    validate_range(
        tuning.households.immigrant_starting_stock_days,
        0.0,
        f32::INFINITY,
        "runtime_tuning.households.immigrant_starting_stock_days",
    )?;
    validate_range(
        tuning.households.immigrant_starting_budget_per_member,
        0.0,
        f32::INFINITY,
        "runtime_tuning.households.immigrant_starting_budget_per_member",
    )?;
    validate_range(
        tuning.households.household_starting_budget_floor,
        0.0,
        f32::INFINITY,
        "runtime_tuning.households.household_starting_budget_floor",
    )?;
    validate_range(
        tuning.households.water_sewage_cost_per_member_per_day,
        0.0,
        f32::INFINITY,
        "runtime_tuning.households.water_sewage_cost_per_member_per_day",
    )?;
    validate_range(
        tuning.households.customer_savings_days,
        0.0,
        f32::INFINITY,
        "runtime_tuning.households.customer_savings_days",
    )?;
    validate_nonempty_level_array(
        &tuning
            .households
            .residential_move_in_min_reserve_days_by_level,
        "runtime_tuning.households.residential_move_in_min_reserve_days_by_level",
        0.0,
        f32::INFINITY,
    )?;
    let income_ratios = &tuning.households.residential_income_ratio_min_by_level;
    validate_nonempty_level_array(
        income_ratios,
        "runtime_tuning.households.residential_income_ratio_min_by_level",
        0.0,
        f32::INFINITY,
    )?;
    let move_in_levels = tuning
        .households
        .residential_move_in_min_reserve_days_by_level
        .len();
    if income_ratios.len() != move_in_levels || income_ratios.len() > HOME_LEVELS {
        return Err(format!(
            "runtime_tuning.households.residential_income_ratio_min_by_level must have one entry \
             per level of residential_move_in_min_reserve_days_by_level ({move_in_levels}), at \
             most {HOME_LEVELS}"
        ));
    }
    validate_nonempty_level_array(
        &tuning.households.residential_stay_min_reserve_days_by_level,
        "runtime_tuning.households.residential_stay_min_reserve_days_by_level",
        0.0,
        f32::INFINITY,
    )?;
    if tuning.households.stay_failure_days_before_eviction == 0 {
        return Err(
            "runtime_tuning.households.stay_failure_days_before_eviction must be > 0".to_owned(),
        );
    }
    validate_happiness(&tuning.happiness)?;
    validate_nonempty_level_array(
        &tuning.viability.residential_min_occupancy_ratio_for_upgrade,
        "runtime_tuning.viability.residential_min_occupancy_ratio_for_upgrade",
        0.0,
        1.0,
    )?;
    validate_nonempty_level_array(
        &tuning
            .viability
            .residential_max_occupancy_ratio_for_downgrade,
        "runtime_tuning.viability.residential_max_occupancy_ratio_for_downgrade",
        0.0,
        1.0,
    )?;
    validate_range(
        tuning
            .viability
            .nonresidential_min_staffing_ratio_for_upgrade,
        0.0,
        1.0,
        "runtime_tuning.viability.nonresidential_min_staffing_ratio_for_upgrade",
    )?;
    validate_range(
        tuning.viability.industrial_min_input_coverage_for_upgrade,
        0.0,
        1.0,
        "runtime_tuning.viability.industrial_min_input_coverage_for_upgrade",
    )?;
    validate_range(
        tuning.viability.industrial_min_output_headroom_for_upgrade,
        0.0,
        1.0,
        "runtime_tuning.viability.industrial_min_output_headroom_for_upgrade",
    )?;
    validate_range(
        tuning.owa_import_price_multiplier,
        1.0,
        f32::INFINITY,
        "runtime_tuning.owa_import_price_multiplier",
    )?;
    validate_range(
        tuning.owa_export_price_multiplier,
        0.0,
        1.0,
        "runtime_tuning.owa_export_price_multiplier",
    )?;
    validate_range(
        tuning.owa_distress_liquidation_multiplier,
        0.0,
        tuning.owa_export_price_multiplier,
        "runtime_tuning.owa_distress_liquidation_multiplier",
    )?;
    Ok(())
}

fn validate_work_profiles(clock: &OperationalClockRuntimeTuning) -> Result<(), String> {
    if clock.work_profiles.is_empty() {
        return Err("runtime_tuning.operational_clock.work_profiles must not be empty".to_owned());
    }
    let duplicates = duplicate_ids(
        clock
            .work_profiles
            .iter()
            .map(|profile| profile.id.as_str()),
    );
    if let Some(duplicate) = duplicates.into_iter().next() {
        return Err(format!(
            "runtime_tuning.operational_clock.work_profiles contains duplicate id '{duplicate}'"
        ));
    }
    for profile in &clock.work_profiles {
        if profile.id.trim().is_empty() {
            return Err(
                "runtime_tuning.operational_clock.work_profiles[*].id must not be empty".to_owned(),
            );
        }
        if profile.arrival_windows.is_empty() || profile.departure_windows.is_empty() {
            return Err(format!(
                "runtime_tuning.operational_clock.work_profiles.{} must define arrival_windows and departure_windows",
                profile.id
            ));
        }
        if profile.arrival_windows.len() != profile.departure_windows.len() {
            return Err(format!(
                "runtime_tuning.operational_clock.work_profiles.{} must use matching arrival/departure window counts",
                profile.id
            ));
        }
        if profile.reliability_buffer_minutes == 0 {
            return Err(format!(
                "runtime_tuning.operational_clock.work_profiles.{}.reliability_buffer_minutes must be > 0",
                profile.id
            ));
        }
        for (idx, window) in profile.arrival_windows.iter().enumerate() {
            validate_minute_window(
                *window,
                &format!(
                    "runtime_tuning.operational_clock.work_profiles.{}.arrival_windows[{idx}]",
                    profile.id
                ),
            )?;
        }
        for (idx, window) in profile.departure_windows.iter().enumerate() {
            validate_minute_window(
                *window,
                &format!(
                    "runtime_tuning.operational_clock.work_profiles.{}.departure_windows[{idx}]",
                    profile.id
                ),
            )?;
        }
    }
    for (zone_type, profile_id) in &clock.work_profile_by_zone_type {
        validate_zone_type_key(
            zone_type,
            "runtime_tuning.operational_clock.work_profile_by_zone_type",
        )?;
        if !clock
            .work_profiles
            .iter()
            .any(|profile| profile.id == *profile_id)
        {
            return Err(format!(
                "runtime_tuning.operational_clock.work_profile_by_zone_type.{zone_type} references missing profile '{profile_id}'"
            ));
        }
    }
    Ok(())
}

fn validate_freight_profiles(clock: &OperationalClockRuntimeTuning) -> Result<(), String> {
    if clock.freight_profiles.is_empty() {
        return Err(
            "runtime_tuning.operational_clock.freight_profiles must not be empty".to_owned(),
        );
    }
    let duplicates = duplicate_ids(
        clock
            .freight_profiles
            .iter()
            .map(|profile| profile.id.as_str()),
    );
    if let Some(duplicate) = duplicates.into_iter().next() {
        return Err(format!(
            "runtime_tuning.operational_clock.freight_profiles contains duplicate id '{duplicate}'"
        ));
    }
    for profile in &clock.freight_profiles {
        if profile.id.trim().is_empty() {
            return Err(
                "runtime_tuning.operational_clock.freight_profiles[*].id must not be empty"
                    .to_owned(),
            );
        }
        if profile.preferred_windows.is_empty() {
            return Err(format!(
                "runtime_tuning.operational_clock.freight_profiles.{} must define preferred_windows",
                profile.id
            ));
        }
        for (idx, window) in profile.preferred_windows.iter().enumerate() {
            validate_minute_window(
                *window,
                &format!(
                    "runtime_tuning.operational_clock.freight_profiles.{}.preferred_windows[{idx}]",
                    profile.id
                ),
            )?;
        }
        validate_range(
            profile.outside_window_cost_multiplier,
            1.0,
            10.0,
            &format!(
                "runtime_tuning.operational_clock.freight_profiles.{}.outside_window_cost_multiplier",
                profile.id
            ),
        )?;
    }
    for (zone_type, profile_id) in &clock.freight_profile_by_zone_type {
        validate_zone_type_key(
            zone_type,
            "runtime_tuning.operational_clock.freight_profile_by_zone_type",
        )?;
        if !clock
            .freight_profiles
            .iter()
            .any(|profile| profile.id == *profile_id)
        {
            return Err(format!(
                "runtime_tuning.operational_clock.freight_profile_by_zone_type.{zone_type} references missing profile '{profile_id}'"
            ));
        }
    }
    Ok(())
}

fn validate_minute_window(window: MinuteWindow, label: &str) -> Result<(), String> {
    let day_minutes: u16 = 24 * 60;
    if window.start_minute >= day_minutes
        || window.end_minute > day_minutes
        || window.start_minute >= window.end_minute
    {
        return Err(format!(
            "{label} must satisfy 0 <= start_minute < end_minute <= {}",
            day_minutes
        ));
    }
    Ok(())
}

fn validate_zone_type_key(zone_type: &str, label: &str) -> Result<(), String> {
    match zone_type {
        "commercial" | "industrial" | "residential" => Ok(()),
        other => Err(format!(
            "{label} contains unsupported zone_type key '{other}'"
        )),
    }
}

fn validate_nonempty_level_array(
    values: &[f32],
    label: &str,
    min_value: f32,
    max_value: f32,
) -> Result<(), String> {
    if values.is_empty() {
        return Err(format!("{label} must contain at least one level value"));
    }
    for (idx, value) in values.iter().copied().enumerate() {
        validate_range(value, min_value, max_value, &format!("{label}[{idx}]"))?;
    }
    Ok(())
}

fn validate_nonempty_u16_level_array(values: &[u16], label: &str) -> Result<(), String> {
    if values.is_empty() {
        return Err(format!("{label} must contain at least one level value"));
    }
    for (idx, value) in values.iter().copied().enumerate() {
        if value == 0 {
            return Err(format!("{label}[{idx}] must be > 0"));
        }
    }
    Ok(())
}
