// SPDX-License-Identifier: GPL-3.0-or-later

//! The day record `SIM-02`'s envelope samples at each day's start
//! (`docs/simulation.md#behaviour-envelope-sim-02-a`), shared by the envelope tests and the
//! `metrum-game` tool (`TOOLS-54`, `query day`) so the two cannot drift: the layout-independent
//! state fingerprint, the departures a sampled day adds to the city record, and the envelope's
//! workloads. Reads and the fixtures' own mutators only; nothing in the game calls it.

use super::super::scenario::GrowthDayRecord;
use super::super::state::SimCore;
use crate::simulation::economy::definitions::{
    RuntimeEconomyCatalog, load_runtime_economy_catalog,
};
use std::hash::{DefaultHasher, Hash, Hasher};

/// Layout-independent state hash of `core` with its city `record`: plain values only, in dense
/// order, so a change of entity storage or references that leaves the simulation identical keeps
/// the hash. Named parts let a failed comparison say where the states first differ. O(agents +
/// buildings + households + shipments).
pub(crate) fn semantic_fingerprint(
    core: &SimCore,
    record: &GrowthDayRecord,
) -> Vec<(&'static str, u64)> {
    let mut parts = Vec::with_capacity(8);
    let mut part = |name: &'static str, fill: &dyn Fn(&mut DefaultHasher)| {
        let mut hasher = DefaultHasher::new();
        fill(&mut hasher);
        parts.push((name, hasher.finish()));
    };
    part("clock", &|h| {
        (core.time.day_index, core.time.minute_of_day).hash(h);
        core.time.time_elapsed.to_bits().hash(h);
    });
    part("record", &|h| {
        (
            record.households,
            record.residents,
            record.employed,
            record.jobs,
            record.buildings,
            record.vacant_homes,
            record.vacancy_reserve,
            record.unhoused_households,
            record.net_open_jobs,
            record.departures,
        )
            .hash(h);
        record.treasury.to_bits().hash(h);
    });
    part("agents", &|h| {
        let a = &core.agents.agents;
        a.len().hash(h);
        for i in 0..a.len() {
            (
                a.pos_x[i].to_bits(),
                a.pos_y[i].to_bits(),
                a.speed[i].to_bits(),
                a.lane_distance[i].to_bits(),
                a.activity[i],
                a.transit[i],
                a.transit_mode[i],
                a.age_group[i],
                a.pending_household_size[i],
                a.freight_shipment_id[i],
                a.happiness[i].to_bits(),
            )
                .hash(h);
        }
    });
    part("buildings", &|h| {
        core.allocator.buildings.len().hash(h);
        for b in &core.allocator.buildings {
            (
                b.parcel_id.raw(),
                b.build_generation,
                b.economy_profile_runtime_id,
                b.level,
                b.occupancy,
                b.worker_count,
                b.is_deserted,
                b.operating_budget.to_bits(),
                b.revenue.to_bits(),
            )
                .hash(h);
            for units in &b.resource_inventory {
                units.to_bits().hash(h);
            }
        }
    });
    part("households", &|h| {
        core.households.households.len().hash(h);
        for household in &core.households.households {
            (
                household.budget.to_bits(),
                household.stock.to_bits(),
                household.member_count,
                household.replenishment_state,
                household.reserved_amount.to_bits(),
                household.reserved_total_cost.to_bits(),
            )
                .hash(h);
        }
    });
    part("shipments", &|h| {
        for shipment in &core.logistics.shipments {
            (
                shipment.id,
                shipment.status.code(),
                shipment.resource_runtime_id,
                shipment.amount.to_bits(),
                shipment.total_cost.to_bits(),
                shipment.freight_cost.to_bits(),
            )
                .hash(h);
        }
    });
    part("treasury", &|h| {
        core.treasury.balance.to_bits().hash(h);
        core.pending_demand_spawns.len().hash(h);
    });
    parts
}

/// The day fingerprint of the envelope's `SIM02_DAY` record: one hash of the named parts.
pub(crate) fn day_fingerprint(parts: &[(&'static str, u64)]) -> u64 {
    crate::debug::work::debug_hash(parts)
}

/// The departures a sampled day adds to the city record: the day's housing balance when the
/// frame that entered the day ended at midnight, as the envelope counts them. O(1).
pub(crate) fn sampled_day_departures(core: &SimCore) -> u32 {
    if core.time.minute_of_day == 0 {
        core.demand.housing_balance().2
    } else {
        0
    }
}

/// Starts the `ECON-62` flow counts (evictions and departures) unless they already run.
pub(crate) fn watch_food_aid(core: &mut SimCore) {
    if !core.households.food_aid_watched() {
        core.households
            .watch_food_aid(&catalog(), core.fiscal_policy.household_vat_rate);
    }
}

/// The `ECON-62` food aid counts now, with the flows since the watch started or was last taken
/// (`null` without a watch). Not part of the day fingerprint. O(households).
pub(crate) fn food_aid_counts(core: &SimCore) -> serde_json::Value {
    let mut counts = serde_json::json!(core.households.food_aid_state(
        core.allocator.buildings.len(),
        &catalog(),
        &core.fiscal_policy,
    ));
    counts["flows"] = serde_json::json!(core.households.food_aid_flows());
    counts
}

fn catalog() -> std::sync::Arc<RuntimeEconomyCatalog> {
    load_runtime_economy_catalog()
        .unwrap_or_else(|err| panic!("could not load built-in runtime economy catalog: {err}"))
}

/// Raises commercial and industrial property tax to the fiscal-stress fixture's level.
pub(crate) fn apply_fiscal_stress(core: &mut SimCore) {
    for policy in [
        crate::simulation::economy::fiscal::POLICY_COMMERCIAL_PROPERTY_TAX,
        crate::simulation::economy::fiscal::POLICY_INDUSTRIAL_PROPERTY_TAX,
    ] {
        assert!(core.set_fiscal_policy_value(policy, 500.0));
    }
}

/// Every tenth household leaves at once: its home and jobs open, so demand admits newcomers
/// over the next days and the arrival burst limit has hours to check (`SIM-02-E`).
pub(crate) fn apply_arrival_wave(core: &mut SimCore) {
    let mut leaving: Vec<usize> = (0..core.households.households.len()).step_by(10).collect();
    core.households
        .remove_households(&mut leaving, &mut core.agents, &mut core.allocator);
}

/// Applies the envelope's workload `name` (`baseline`, `fiscal_stress` or `arrivals`) to a
/// freshly built city; `Err` names an unknown one.
pub(crate) fn apply_workload(core: &mut SimCore, name: &str) -> Result<(), String> {
    match name {
        "baseline" => {}
        "fiscal_stress" => apply_fiscal_stress(core),
        "arrivals" => apply_arrival_wave(core),
        other => return Err(format!("unknown workload '{other}' (baseline, fiscal_stress, arrivals)")),
    }
    Ok(())
}
