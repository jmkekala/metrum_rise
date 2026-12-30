// SPDX-License-Identifier: GPL-3.0-or-later

//! Household transfer payment and treasury interaction.

use super::HouseholdSystem;
use crate::debug_log;
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::economy::definitions::RuntimeEconomyTuning;
use crate::simulation::economy::fiscal::CityFiscalPolicy;

impl HouseholdSystem {
    #[cfg(test)]
    pub(crate) fn pay_unemployment_benefits(
        &mut self,
        allocator: &BuildingAllocator,
        treasury_balance: &mut f64,
    ) {
        let policy = CityFiscalPolicy {
            pension_per_elder_per_day: 0.0,
            child_support_per_child_per_day: 0.0,
            ..Default::default()
        };
        self.pay_household_transfers(allocator, treasury_balance, &policy);
    }

    /// Every household's transfers at once, as their daily phases would pay them.
    #[cfg(test)]
    pub(crate) fn pay_household_transfers(
        &mut self,
        allocator: &BuildingAllocator,
        treasury_balance: &mut f64,
        policy: &CityFiscalPolicy,
    ) {
        let tuning = crate::simulation::economy::definitions::load_runtime_economy_tuning().unwrap();
        self.ensure_daily_ledger_len();
        for household_id in 0..self.households.len() {
            self.pay_household_transfer(household_id, allocator, treasury_balance, policy, &tuning);
        }
    }

    /// Pays household `household_id`'s daily transfers at its daily phase (`SIM-02-G`):
    /// unemployment benefit for its adults not paid a wage in its window, pensions and child
    /// support, while the treasury holds cash. When the treasury runs out, slot order
    /// decides who is paid. Notes what it paid beside what the starting rates of `tuning` would
    /// have given (`CIV-08`). O(1).
    pub(super) fn pay_household_transfer(
        &mut self,
        household_id: usize,
        allocator: &BuildingAllocator,
        treasury_balance: &mut f64,
        policy: &CityFiscalPolicy,
        tuning: &RuntimeEconomyTuning,
    ) {
        let household = &mut self.households[household_id];
        if household.member_count == 0 {
            return;
        }
        let ledger = &mut self.daily_ledgers[household_id];
        // Each member's wage falls once in any 24-hour window, so the adults not paid in this
        // one are the household's unemployed, including workers an insolvent employer could
        // not pay before it closed (`SIM-02-G`).
        let unemployed = household.adult_count.saturating_sub(ledger.paid_workers);
        ledger.unemployed_adults = unemployed;
        // Adults due a benefit today by the policy, and by its starting value.
        let mut due = [0; 2];
        if allocator.household_capacity(household.home_building_id) > 0 {
            if unemployed == 0 {
                household.unemployment_days_elapsed = 0;
            } else {
                let days = household.unemployment_days_elapsed;
                let limits = [policy.unemployment_max_days, tuning.unemployment_max_days];
                due = limits.map(|limit| if days < limit { unemployed } else { 0 });
                // A shorter limit of the player's does not stop the count: without a benefit the
                // family counts as short of support to the end of the usual days, not for good.
                if days < limits[0].max(limits[1]) {
                    household.unemployment_days_elapsed = days + 1;
                }
            }
        }
        let unemployment_claim =
            f32::from(due[0]) * policy.unemployment_benefit_per_adult_per_day.max(0.0);
        let normal = f32::from(due[1]) * tuning.unemployment_daily_benefit_per_member
            + f32::from(household.elder_count) * tuning.pension_daily_benefit_per_elder
            + f32::from(household.child_count) * tuning.child_support_daily_benefit_per_child;
        let pension_claim =
            household.elder_count as f32 * policy.pension_per_elder_per_day.max(0.0);
        let child_support_claim =
            household.child_count as f32 * policy.child_support_per_child_per_day.max(0.0);
        ledger.transfer_claim += unemployment_claim + pension_claim + child_support_claim;
        let unemployment_paid = pay_transfer_claim(treasury_balance, unemployment_claim);
        let pension_paid = pay_transfer_claim(treasury_balance, pension_claim);
        let child_support_paid = pay_transfer_claim(treasury_balance, child_support_claim);
        let paid = unemployment_paid + pension_paid + child_support_paid;
        ledger.support = [paid, normal];
        if paid <= 0.0 {
            return;
        }
        household.budget += paid;
        ledger.unemployment_benefit_income += unemployment_paid;
        ledger.pension_income += pension_paid;
        ledger.child_support_income += child_support_paid;
        let totals = &mut self.day_totals;
        totals.unemployment_benefits += f64::from(unemployment_paid);
        totals.pensions += f64::from(pension_paid);
        totals.child_support += f64::from(child_support_paid);
        debug_log!(
            "economy",
            "household_transfer_recipient: household_id={} unemployed_adults={} elders={} children={} paid={:.1} unemployment={:.1} pension={:.1} child_support={:.1} unemployment_days_elapsed={}",
            household_id,
            unemployed,
            household.elder_count,
            household.child_count,
            paid,
            unemployment_paid,
            pension_paid,
            child_support_paid,
            household.unemployment_days_elapsed
        );
    }
}

pub(super) fn pay_transfer_claim(treasury_balance: &mut f64, claim: f32) -> f32 {
    if claim <= 0.0 || *treasury_balance <= 0.0 {
        return 0.0;
    }
    if *treasury_balance >= claim as f64 {
        *treasury_balance -= claim as f64;
        claim
    } else {
        let paid = (*treasury_balance).max(0.0) as f32;
        *treasury_balance = 0.0;
        paid
    }
}
