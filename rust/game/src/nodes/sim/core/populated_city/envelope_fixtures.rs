// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `envelope` that other test modules use too.

use crate::debug::money::{MONEY_FLOW_COUNT, snapshot as money_snapshot};
use crate::nodes::sim::core::populated_city::PopulatedCity;
use crate::nodes::sim::core::state::SimCore;
use crate::simulation::economy::agents::fetch_base;
use crate::simulation::economy::households::REPLENISHMENT_SHOPPING_TO_STORE;
use crate::simulation::economy::logistics::{ShipmentEndpoint, ShipmentStatus};
use std::collections::BTreeMap;

pub(super) const VIOLATION_EXAMPLES: usize = 8;

/// Raises commercial and industrial property tax to the fiscal-stress fixture's level.
pub(super) fn apply_fiscal_stress(city: &mut PopulatedCity) {
    super::day_record::apply_fiscal_stress(&mut city.core);
}

/// Money held inside the city outside the treasury: business and household cash, shoppers'
/// reserved purchases, paid shipments still travelling to a building and the service-sales pool
/// between households and stores (`SIM-02-I`).
fn private_cash(core: &SimCore) -> f64 {
    let buildings: f64 = core
        .allocator
        .buildings
        .iter()
        .map(|b| f64::from(b.operating_budget))
        .sum();
    let households: f64 = core
        .households
        .households
        .iter()
        .map(|h| {
            f64::from(h.budget)
                + if h.replenishment_state == REPLENISHMENT_SHOPPING_TO_STORE {
                    f64::from(h.reserved_total_cost)
                } else {
                    0.0
                }
        })
        .sum();
    let escrow: f64 = core
        .logistics
        .shipments
        .iter()
        .filter(|s| {
            s.status == ShipmentStatus::InTransit
                && matches!(s.destination, ShipmentEndpoint::Building(_))
        })
        .map(|s| f64::from(s.total_cost))
        .sum();
    buildings + households + escrow + core.households.service_sales.money()
}

/// Running money-conservation check: the change of city money between two checks must equal
/// the recorded boundary flows. The treasury enters as an exact `f64` difference, so the large
/// fixture treasury does not hide small residuals.
pub(in crate::nodes::sim::core) struct MoneyCheck {
    pub(super) treasury: f64,
    private_cash: f64,
    pub(super) flows: [f64; MONEY_FLOW_COUNT],
}

impl MoneyCheck {
    pub(in crate::nodes::sim::core) fn new(core: &SimCore) -> Self {
        Self {
            treasury: core.treasury.balance,
            private_cash: private_cash(core),
            flows: money_snapshot(),
        }
    }

    /// Residual since the previous check, and the recorded flows by kind.
    pub(in crate::nodes::sim::core) fn advance(
        &mut self,
        core: &SimCore,
    ) -> (f64, [f64; MONEY_FLOW_COUNT]) {
        let next = Self::new(core);
        let flows: [f64; MONEY_FLOW_COUNT] = std::array::from_fn(|i| next.flows[i] - self.flows[i]);
        let change = (next.treasury - self.treasury) + (next.private_cash - self.private_cash);
        *self = next;
        (change - flows.iter().sum::<f64>(), flows)
    }
}

/// Reference, occupancy and job consistency. Returns violation counts by rule and a few
/// examples. Job counts are only rebuilt by the economy, so `jobs` asks for that rule too.
pub(in crate::nodes::sim::core) fn reference_violations(
    core: &SimCore,
    jobs: bool,
) -> (BTreeMap<&'static str, u64>, Vec<String>) {
    let mut counts = BTreeMap::new();
    let mut examples = Vec::new();
    let mut fail = |rule: &'static str, detail: String| {
        *counts.entry(rule).or_insert(0) += 1;
        if examples.len() < VIOLATION_EXAMPLES {
            examples.push(format!("{rule}: {detail}"));
        }
    };
    let buildings = core.allocator.buildings.len();
    let households = &core.households.households;
    let agents = &core.agents.agents;
    let shipments = &core.logistics.shipments;
    let building_ref = |index: usize| index == usize::MAX || index < buildings;
    let mut homed = vec![0_u32; buildings];
    let mut workers = vec![0_u32; buildings];
    let mut pupils = vec![0_u32; buildings];
    let mut patients = vec![0_u32; buildings];
    for i in 0..agents.len() {
        for (rule, index) in [
            ("agent_home", agents.home_building[i]),
            ("agent_work", agents.work_building[i]),
            ("agent_school", agents.school_building[i]),
            ("agent_care", agents.care_building[i]),
            ("agent_current", agents.current_building[i]),
            ("agent_target", agents.target_building[i]),
        ] {
            if !building_ref(index) {
                fail(rule, format!("agent {i} -> building {index}"));
            }
        }
        if let Some(count) = workers.get_mut(agents.work_building[i]) {
            *count += 1;
        }
        if let Some(count) = pupils.get_mut(agents.school_building[i]) {
            *count += 1;
        }
        if let Some(count) = patients.get_mut(agents.care_building[i]) {
            *count += 1;
        }
        let household = agents.household_id[i];
        if agents.pending_household_size[i] > 0 {
            if let Some(count) = homed.get_mut(agents.home_building[i]) {
                *count += 1;
            }
        } else if household != usize::MAX {
            match households.get(household) {
                None => fail(
                    "agent_household",
                    format!("agent {i} -> household {household}"),
                ),
                Some(record) if record.home_building_id != agents.home_building[i] => fail(
                    "agent_household_home",
                    format!(
                        "agent {i} home {} household {household} home {}",
                        agents.home_building[i], record.home_building_id
                    ),
                ),
                Some(_) => {}
            }
        }
        let shipment_id = agents.freight_shipment_id[i];
        if let Some(base) = fetch_base(shipment_id) {
            // A hearse has a fetch of its cemetery instead (`ECON-74`), an ambulance one of its
            // hospital (`CIV-04`).
            let vehicle = core.agents.handles.handle(i);
            let base = core.allocator.building_handles.resolve(base);
            let owned = (core.households.graveyards.yards().iter())
                .filter(|yard| Some(yard.building) == base)
                .any(|yard| yard.fetches().iter().any(|fetch| fetch.vehicle == vehicle))
                || (core.households.hospitals.rows().iter())
                    .filter(|row| Some(row.building) == base)
                    .any(|row| row.fetches().iter().any(|fetch| fetch.vehicle == vehicle));
            if !owned {
                fail("hearse_fetch", format!("hearse or ambulance {i} has no fetch"));
            }
        } else if shipment_id != u64::MAX {
            match shipments.binary_search_by_key(&shipment_id, |s| s.id) {
                Ok(position)
                    if core.agents.resolve_agent(shipments[position].carrier) != Some(i) =>
                {
                    fail(
                        "carrier_shipment",
                        format!(
                            "agent {i} carries shipment {shipment_id} assigned to {:?}",
                            shipments[position].carrier
                        ),
                    )
                }
                Ok(_) => {}
                Err(_) => fail(
                    "carrier_shipment_missing",
                    format!("agent {i} carries missing shipment {shipment_id}"),
                ),
            }
        }
    }
    // An admitted household waiting for the `admissions` queue holds its home's place
    // (`SIM-02-J`).
    for admission in &core.households.admission_requests {
        if let Some(home) = core.allocator.building_handles.resolve(admission.home) {
            homed[home] += 1;
        }
    }
    for (id, household) in households.iter().enumerate() {
        if !building_ref(household.home_building_id) {
            fail(
                "household_home",
                format!("household {id} -> building {}", household.home_building_id),
            );
        }
        if let Some(count) = homed.get_mut(household.home_building_id) {
            *count += 1;
        }
        // Bound for a church (`ECON-62`) its grocery may be gone until its next hourly phase.
        if household.replenishment_state == REPLENISHMENT_SHOPPING_TO_STORE
            && household.shopping_goal() >= buildings
        {
            fail(
                "household_store",
                format!(
                    "household {id} shops at building {}",
                    household.shopping_goal()
                ),
            );
        }
    }
    for shipment in shipments {
        for endpoint in [shipment.source, shipment.destination] {
            if let ShipmentEndpoint::Building(index) = endpoint
                && index >= buildings
            {
                fail(
                    "shipment_building",
                    format!("shipment {} -> building {index}", shipment.id),
                );
            }
        }
        if !shipment.carrier.is_none()
            && core
                .agents
                .resolve_agent(shipment.carrier)
                .is_none_or(|carrier| agents.freight_shipment_id[carrier] != shipment.id)
        {
            fail(
                "shipment_carrier",
                format!("shipment {} -> {:?}", shipment.id, shipment.carrier),
            );
        }
    }
    for (index, building) in core.allocator.buildings.iter().enumerate() {
        if building.occupancy != homed[index] {
            fail(
                "occupancy",
                format!(
                    "building {index} occupancy {} homes {}",
                    building.occupancy, homed[index]
                ),
            );
        }
        let capacity = core.allocator.household_capacity(index);
        if capacity > 0 && homed[index] > capacity {
            fail(
                "occupancy_capacity",
                format!("building {index} homes {} of {capacity}", homed[index]),
            );
        }
        if building.enrolled != pupils[index] {
            let detail = format!("building {index} enrolled {} pupils {}", building.enrolled, pupils[index]);
            fail("enrolled", detail);
        }
        if building.patients != patients[index] {
            let detail = format!("building {index} patients {} beds held {}", building.patients, patients[index]);
            fail("patients", detail);
        }
        if jobs && building.worker_count != workers[index] {
            fail(
                "worker_count",
                format!(
                    "building {index} worker_count {} workers {}",
                    building.worker_count, workers[index]
                ),
            );
        }
    }
    (counts, examples)
}
