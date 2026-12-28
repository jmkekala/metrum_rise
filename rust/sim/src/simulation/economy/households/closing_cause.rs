// SPDX-License-Identifier: GPL-3.0-or-later

//! Why a business near bankruptcy fails, for the city's phone (`UI-25`). Read only: nothing in the
//! economy depends on it, and it tells what the building shows now, not what led there.

use super::metrics::building_operation_factors;
use crate::simulation::buildings::allocator::Building;
use crate::simulation::economy::definitions::RuntimeEconomyCatalog;
use crate::simulation::zoning::ZoneType;

/// Below this share of what it needs, staff, stock or sales are what holds a business back.
const SHORT: f32 = 0.5;

/// What holds a failing business back, the first of these that is short.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClosingCause {
    /// It has `workers` for `jobs`.
    Workers {
        /// Workers it has.
        workers: u32,
        /// Workers it needs.
        jobs: u32,
    },
    /// It has too little of the goods it works with.
    Inputs,
    /// A shop sells little of what it could, or a producer's store is full.
    Customers,
    /// None of them is short: it costs more than it earns.
    Costs,
}

/// The cause for a business whose last day ended in distress and which closes for good if this one
/// does too (`docs/economy.md` "Building Bankruptcy"); `None` for any other. O(ports).
pub fn closing_cause(
    catalog: &RuntimeEconomyCatalog,
    building: &Building,
) -> Option<ClosingCause> {
    if !building.budget_distress
        || building.is_deserted
        || building.broken
        || building.economy_broken
        || building.is_under_construction()
    {
        return None;
    }
    let Some(profile) = catalog.profile_by_runtime_id(building.economy_profile_runtime_id) else {
        return Some(ClosingCause::Costs);
    };
    let factors = building_operation_factors(catalog, building, profile);
    let (workers, jobs) = (factors.effective_workers, factors.active_worker_capacity);
    Some(if (workers as f32) < jobs as f32 * SHORT {
        ClosingCause::Workers { workers, jobs }
    } else if factors.input_factor < SHORT {
        ClosingCause::Inputs
    } else if factors.output_headroom_factor < SHORT
        || (building.zone_type == ZoneType::Commercial && building.funded_activity < SHORT)
    {
        ClosingCause::Customers
    } else {
        ClosingCause::Costs
    })
}
