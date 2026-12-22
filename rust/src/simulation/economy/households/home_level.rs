// SPDX-License-Identifier: GPL-3.0-or-later

//! What a home level asks of a household that would move into it (`ECON-40`,
//! `docs/economy.md#income-test-for-a-home-level-econ-40`).
//!
//! The housing queue tests the household at hand. The demand planner reads the same income test
//! as one bit per level folded into its snapshot, so planning and moving cannot disagree.

use super::Household;
use super::metrics::{HouseholdEssentials, level_tuning_value};
use crate::simulation::economy::definitions::{
    HOME_LEVELS, HouseholdRuntimeTuning, RuntimeEconomyCatalog, RuntimeEconomyTuning,
};
use crate::simulation::economy::fiscal::{CityFiscalPolicy, daily_property_tax, tax_amount};
use crate::simulation::zoning::ZoneType;

/// `income_levels` of a household that passes the income test for every level, and the
/// identity of the AND over a building's households.
pub(crate) const ALL_INCOME_LEVELS: u8 = u8::MAX;

/// Position of home level `level` among the [`HOME_LEVELS`], from 0.
pub(crate) fn home_level_index(level: u8) -> usize {
    usize::from(level.max(1) - 1).min(HOME_LEVELS - 1)
}

/// Whether the income bits `income_levels` ([`HomeLevelTerms::income_levels`]) hold `level`'s.
pub(crate) fn income_allows_level(income_levels: u8, level: u8) -> bool {
    income_levels & (2 << home_level_index(level)) != 0
}

/// What moving into a home of each level asks of a household (`ECON-40`,
/// `docs/economy.md#income-test-for-a-home-level-econ-40`): reserve days, and a recurring net
/// income of at least the level's ratio of the household's essential daily cost there. Staying
/// asks only the reserve. The planner's bits and the household's own move read this one test.
#[derive(Clone, Copy)]
pub(crate) struct HomeLevelTerms<'a> {
    essentials: HouseholdEssentials,
    tuning: &'a HouseholdRuntimeTuning,
    fiscal: &'a CityFiscalPolicy,
}

impl<'a> HomeLevelTerms<'a> {
    /// The terms under `fiscal`. O(profile ports²): build once per pass, not per household.
    pub(crate) fn new(
        catalog: &RuntimeEconomyCatalog,
        tuning: &'a RuntimeEconomyTuning,
        fiscal: &'a CityFiscalPolicy,
    ) -> Self {
        Self {
            essentials: HouseholdEssentials::new(catalog, tuning, fiscal.household_vat_rate),
            tuning: &tuning.households,
            fiscal,
        }
    }

    /// Whether `household`, holding `reserve_days` of reserves, may take a home of `level`. O(1).
    pub(crate) fn qualifies(&self, household: &Household, reserve_days: f32, level: u8) -> bool {
        reserve_days + f32::EPSILON
            >= level_tuning_value(
                &self.tuning.residential_move_in_min_reserve_days_by_level,
                level,
            )
            && self.income_qualifies(household, level)
    }

    /// The levels whose income test `household` passes: bit `L` for level `L`. O(levels).
    pub(crate) fn income_levels(&self, household: &Household) -> u8 {
        (1..=HOME_LEVELS as u8)
            .filter(|&level| self.income_qualifies(household, level))
            .fold(0, |levels, level| levels | 1 << level)
    }

    fn income_qualifies(&self, household: &Household, level: u8) -> bool {
        let level = home_level_index(level) as u8 + 1;
        self.recurring_net_income(household)
            >= level_tuning_value(&self.tuning.residential_income_ratio_min_by_level, level)
                * self.essential_cost(household, level)
    }

    // Net wages and permanent transfers a day, as `ECON-23` counts them: no unemployment
    // benefit and no savings.
    pub(super) fn recurring_net_income(&self, household: &Household) -> f32 {
        let gross = household.gross_daily_wages.max(0.0);
        gross - tax_amount(gross, self.fiscal.income_tax_rate)
            + f32::from(household.elder_count) * self.fiscal.pension_per_elder_per_day
            + f32::from(household.child_count) * self.fiscal.child_support_per_child_per_day
    }

    // Essentials, home electricity and property tax a day in a home of `level`.
    pub(super) fn essential_cost(&self, household: &Household, level: u8) -> f32 {
        f32::from(household.member_count) * self.essentials.per_member
            + self.essentials.per_home
            + daily_property_tax(ZoneType::Residential, level, self.fiscal)
    }
}
