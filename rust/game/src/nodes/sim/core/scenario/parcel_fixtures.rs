// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `parcel_cases` that other test modules use too.

use crate::nodes::sim::core::frame::FRAME_DT_S;
use crate::nodes::sim::core::scenario::{GrowthDayRecord, GrowthScenario};
use crate::nodes::sim::core::state::SimCore;
use std::hash::{DefaultHasher, Hash, Hasher};

// Steps the town frame by frame through `hours` hour boundaries, calling `frame` after every
// frame and `each` after every hour boundary.
pub(super) fn run_hours(
    scenario: &mut GrowthScenario,
    hours: u32,
    mut frame: impl FnMut(&mut SimCore),
    mut each: impl FnMut(&mut SimCore, u32),
) {
    let hour_of =
        |core: &SimCore| core.time.day_index * 24 + u32::from(core.time.minute_of_day) / 60;
    let mut hour = hour_of(&scenario.core);
    let mut passed = 0;
    while passed < hours {
        scenario.core.step_frame(FRAME_DT_S);
        frame(&mut scenario.core);
        let now = hour_of(&scenario.core);
        if now != hour {
            hour = now;
            passed += 1;
            each(&mut scenario.core, passed);
        }
    }
}

// The city as an hour leaves it: every building's land, asset, pose and seed, the queue, the
// built parcels, the yards, and the households and jobs.
pub(super) fn hour_hash(core: &SimCore) -> u64 {
    let mut h = DefaultHasher::new();
    for b in &core.allocator.buildings {
        (
            b.parcel_id.raw(),
            &b.asset_id,
            b.build_generation,
            b.applicant_seed,
            b.center_x.to_bits(),
            b.center_y.to_bits(),
            b.edge_idx,
            b.side,
            b.occupancy,
            b.worker_count,
        )
            .hash(&mut h);
    }
    for spawn in &core.pending_demand_spawns {
        (
            spawn.action.parcel_id.raw(),
            &spawn.action.asset_id,
            spawn.due_minute,
        )
            .hash(&mut h);
    }
    for (id, record) in core.parcels.built().iter() {
        (
            id,
            &record.polygon,
            record.land_use.id(),
            record.build_generation,
        )
            .hash(&mut h);
    }
    // the yards laid and planted, by key, each plant by its value (round T3; a save keeps a
    // hedge's zero yaw without its sign)
    let edits = &core.vegetation_edits;
    for (key, laid) in edits.yard_hedges().chain(edits.yard_planting()) {
        key.hash(&mut h);
        for (cell, p) in laid {
            let bits = [p.x, p.z, p.yaw, p.scale].map(|v| (v + 0.0).to_bits());
            (cell.x, cell.z, bits, p.species, p.variant).hash(&mut h);
        }
    }
    let record = GrowthScenario::record_of_core(core);
    (
        record.households,
        record.residents,
        record.employed,
        record.jobs,
    )
        .hash(&mut h);
    h.finish()
}

impl GrowthScenario {
    pub(super) fn record_of_core(core: &SimCore) -> GrowthDayRecord {
        let city = core.daily_city_flow_diagnostics();
        GrowthDayRecord {
            day: core.time.day_index,
            households: city.active_households,
            residents: city.resident_agents,
            employed: city.employed_agents,
            jobs: city
                .commercial_job_capacity
                .saturating_add(city.industrial_job_capacity),
            buildings: core.allocator.buildings.len() as u32,
            treasury: core.treasury.balance,
            vacant_homes: city.vacant_household_slots,
            vacancy_reserve: 0,
            unhoused_households: city.unhoused_households,
            net_open_jobs: 0,
            departures: 0,
        }
    }
}
