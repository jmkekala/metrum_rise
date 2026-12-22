// SPDX-License-Identifier: GPL-3.0-or-later

//! Business services through the hourly service pool (`ECON-41`, `docs/economy.md`).
//!
//! A business with a service input pays at its hourly phase for its staffed need: the share the
//! last finished hour's office capacity covered at the catalog price into the resource's pool,
//! the rest to the `OWA` at the import price. The offices draw the pool by capacity, as they
//! draw households' payments. A buyer short of cash goes into deficit, as for electricity: a
//! service is a cost, never a production limit.
//!
//! O(service inputs) per building-hour, 0 or 1 for every authored profile; no allocation once
//! the pool's resource vectors are sized.

use super::HouseholdSystem;
use super::metrics::{OPERATIONAL_HOURS_PER_DAY, service_need_units_per_day};
use crate::simulation::buildings::allocator::Building;
use crate::simulation::economy::definitions::RuntimeEconomyCatalog;

impl HouseholdSystem {
    /// Building `building`'s business-service purchases at its hourly phase, after production
    /// and before service stores settle (`ECON-41`). Adds its need to this hour's total and
    /// pays for it at the last finished hour's local share. O(service inputs).
    pub(crate) fn buy_business_services(
        &mut self,
        catalog: &RuntimeEconomyCatalog,
        building: &mut Building,
    ) {
        let Some(profile) = catalog.profile_by_runtime_id(building.economy_profile_runtime_id)
        else {
            return;
        };
        if profile.service_inputs.is_empty() {
            return;
        }
        let sales = &mut self.service_sales;
        sales.ensure_resources(catalog.resource_count());
        for need in &profile.service_inputs {
            let units =
                service_need_units_per_day(building, profile, need) / OPERATIONAL_HOURS_PER_DAY;
            if units <= 0.0 {
                continue;
            }
            let slot = need.resource_runtime_id as usize - 1;
            sales.hour_business_need_by_resource[slot] += units;
            let last_need = sales.business_need_by_resource[slot];
            let local_share = if last_need > 0.0 {
                (sales.capacity_by_resource[slot] / last_need).min(1.0)
            } else {
                0.0
            };
            let local_due = units * local_share * need.unit_price_currency;
            let outside_due = units * (1.0 - local_share) * need.outside_unit_price_currency;
            let bill = local_due + outside_due;
            let paid = (building.operating_budget.max(0.0) / bill).min(1.0);
            // The pool gains exactly what the budget lost.
            let before = building.operating_budget;
            building.operating_budget -= local_due * paid;
            sales.hour_business_collected_by_resource[slot] +=
                f64::from(before) - f64::from(building.operating_budget);
            // The rest leaves the city; an unpaid bill is the existing deficit signal.
            let before = building.operating_budget;
            building.operating_budget -= bill - local_due * paid;
            crate::debug::money::record_change(
                crate::debug::money::MoneyFlow::OutsideUtilities,
                before,
                building.operating_budget,
            );
        }
    }
}
