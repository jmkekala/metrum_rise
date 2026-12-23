// SPDX-License-Identifier: GPL-3.0-or-later

//! `query SAVE stores` and `query SAVE shoppers` (`ECON-22`): what the published funding census
//! gave every store and service store (the households it claimed, its funded jobs) beside what
//! the store has (workers, stock), and every housed household with the stores that claimed its
//! budgets, what the census left unclaimed and the store its shopper is at or on the way to.
//! Distances are straight lines from the home's centre to the store's door, the claims' scan;
//! times are the trip estimate on foot and, for a household that owns a car, by car. `from` is
//! where its shopper sets out from, home or work (`ECON-38`), and work for one on its way from
//! there; null for a home shopper on its way and for any trip under way when the save was
//! loaded. `leg_m` and `leg_s` are of the home and the store all the same.
//! Each claim
//! carries its account's census tag (`ECON-36`): the claim pass that first claimed it, 255 for
//! a whole claim of the staffing sweeps. Read-only.

use crate::nodes::sim::core::SimCore;
use crate::simulation::zoning::ZoneType;
use crate::simulation::economy::definitions::{
    EconomyProfileRuntimeKind, load_runtime_economy_catalog, load_runtime_economy_tuning,
};
use serde_json::{Value, json};

// A building index, or null for none.
fn building(idx: usize) -> Value {
    if idx == usize::MAX { Value::Null } else { idx.into() }
}

/// A row per commercial store or service store. O(buildings + census receipts).
pub(super) fn stores(core: &SimCore) -> (Vec<Value>, Value) {
    let Ok(catalog) = load_runtime_economy_catalog() else {
        return (Vec::new(), json!({"error": "no economy catalog"}));
    };
    let buildings = &core.allocator.buildings;
    let households = &core.households.households;
    let book = &core.households.job_funding.customers;
    // Per owner: households claimed, units claimed, the claims' summed and longest distance.
    let mut claimed = vec![(0u32, 0.0f64, 0.0f64, 0.0f32); buildings.len()];
    // Per owner: units held by account tag (`ECON-36`), as `[tag, units]` in rising tag.
    let mut by_tag = vec![Vec::<(u8, f64)>::new(); buildings.len()];
    book.visit_committed(|owner, household, resource, units| {
        if let (Some(row), Some(tag)) =
            (by_tag.get_mut(owner), book.claim_tag_for_tool(household, resource))
        {
            match row.binary_search_by_key(&tag, |&(t, _)| t) {
                Ok(at) => row[at].1 += units,
                Err(at) => row.insert(at, (tag, units)),
            }
        }
        let (Some(row), Some(home), Some(entrance)) = (
            claimed.get_mut(owner),
            households.get(household).and_then(|h| buildings.get(h.home_building_id)),
            core.allocator.entrances.get(owner),
        ) else {
            return;
        };
        let m = (home.center_x - entrance.door_pos.x).hypot(home.center_y - entrance.door_pos.y);
        row.0 += 1;
        row.1 += units;
        row.2 += f64::from(m) * units;
        row.3 = row.3.max(m);
    });
    let rows: Vec<Value> = buildings
        .iter()
        .enumerate()
        .filter_map(|(idx, b)| {
            let profile = catalog.profile_by_runtime_id(b.economy_profile_runtime_id)?;
            let kind = match profile.kind {
                EconomyProfileRuntimeKind::Store => "store",
                EconomyProfileRuntimeKind::ServiceStore => "service_store",
                _ => return None,
            };
            if !matches!(b.zone_type, ZoneType::Commercial) {
                return None;
            }
            let port = profile.outputs.first()?;
            let door = core.allocator.entrances.get(idx).map(|e| [e.door_pos.x, e.door_pos.y]);
            let (customers, units, metres, longest) = claimed[idx];
            Some(json!({"building": idx, "asset": b.asset_id, "profile": profile.id, "kind": kind,
                "centre": [b.center_x, b.center_y], "door": door,
                "open": !(b.broken || b.economy_broken || b.is_deserted || b.is_under_construction()),
                "resource": port.resource_runtime_id,
                "output": profile.net_output_units_per_day(port),
                "funded_jobs": b.funded_job_capacity, "workers": b.worker_count,
                "stock": b.inventory_units(port.resource_runtime_id),
                "customers": customers, "claimed": units,
                "claim_mean_m": if units > 0.0 { metres / units } else { 0.0 },
                "claim_max_m": longest, "held_by_tag": std::mem::take(&mut by_tag[idx])}))
        })
        .collect();
    let summary = json!({"stores": rows.len(), "households": households.len(),
        "claim_work": book.claim_work(), "claim_calls": book.claim_calls(),
        "claim_passes": book.claim_passes_for_tool(), "contest_work": book.contest_work(),
        "day": core.time.day_index, "minute": core.time.minute_of_day});
    (rows, summary)
}

/// A row per housed household. O(households + census receipts).
pub(super) fn shoppers(core: &SimCore) -> (Vec<Value>, Value) {
    let (Ok(catalog), Ok(tuning)) = (load_runtime_economy_catalog(), load_runtime_economy_tuning()) else {
        return (Vec::new(), json!({"error": "no economy catalog or tuning"}));
    };
    let buildings = &core.allocator.buildings;
    let households = &core.households.households;
    let book = &core.households.job_funding.customers;
    let mut claims = vec![Vec::<Value>::new(); households.len()];
    book.visit_committed(|owner, household, resource, units| {
        if let Some(row) = claims.get_mut(household) {
            row.push(json!([owner, resource, units, book.claim_tag_for_tool(household, resource)]));
        }
    });
    let rows: Vec<Value> = households
        .iter()
        .enumerate()
        .filter_map(|(hid, h)| {
            let home = buildings.get(h.home_building_id)?;
            let store = buildings.get(h.reserved_store_building_id);
            let leg = store.and_then(|_| core.allocator.entrances.get(h.reserved_store_building_id)).map(|e| {
                (home.center_x - e.door_pos.x).hypot(home.center_y - e.door_pos.y)
            });
            let shopper = core.agents.resolve_agent(h.shopping_agent);
            let car = shopper.is_some_and(|i| {
                core.agents.parking_trip[i].phase != crate::simulation::parking::ParkingTripPhase::None
            });
            let seconds = store.and_then(|_| {
                crate::simulation::economy::agents::tick::estimate_building_origin_trip_seconds(
                    h.home_building_id,
                    h.reserved_store_building_id,
                    car,
                    &core.allocator,
                    &core.transit_network,
                    &core.region_graph,
                    &core.agents.pathfind_count,
                    None,
                )
            });
            // The household's one car and whether it could be borrowed now (parked, unreserved).
            let vehicle = core
                .agents
                .household_members(hid)
                .map(|member| core.agents.parking_trip[member].vehicle)
                .find(|vehicle| !vehicle.is_none());
            let borrower = shopper.or_else(|| core.agents.household_members(hid).next());
            let owns_car = vehicle.is_some();
            let car_free = vehicle.zip(borrower).is_some_and(|(vehicle, borrower)| {
                core.parking.available_to(vehicle, core.agents.handles.handle(borrower))
            });
            // A car not free now: the clock seconds (the trip estimates' unit) until it is home
            // by its driver's shift and commute (`ECON-37`), or why there is no estimate.
            let car_return = vehicle.filter(|_| !car_free).map(|vehicle| {
                crate::simulation::economy::agents::tick::car_return_minutes(
                    &core.agents,
                    &core.parking,
                    vehicle,
                    &core.allocator,
                    &tuning.operational_clock,
                    &catalog,
                    core.time.minute_of_day,
                )
            });
            let car_return_s = car_return
                .and_then(|r| r.ok())
                .map(|minutes| f64::from(minutes) * core.time.seconds_per_minute());
            let car_return_none = car_return.and_then(|r| r.err()).map(|cause| cause.name());
            // Travel seconds from home to each claiming store: on foot, and by the household's car.
            let mut owners: Vec<usize> = claims[hid]
                .iter()
                .filter_map(|claim| claim[0].as_u64().map(|owner| owner as usize))
                .collect();
            owners.sort_unstable();
            owners.dedup();
            let claim_s: Vec<Value> = owners
                .into_iter()
                .map(|owner| {
                    let time = |car| {
                        crate::simulation::economy::agents::tick::estimate_building_origin_trip_seconds(
                            h.home_building_id,
                            owner,
                            car,
                            &core.allocator,
                            &core.transit_network,
                            &core.region_graph,
                            &core.agents.pathfind_count,
                            None,
                        )
                    };
                    json!([owner, time(false), if owns_car { time(true) } else { None }])
                })
                .collect();
            Some(json!({"household": hid, "home": h.home_building_id, "car": car, "leg_s": seconds,
                "claim_s": claim_s,
                "owns_car": owns_car, "car_free": car_free,
                "car_return_s": car_return_s, "car_return_none": car_return_none,
                "has_car": h.shopping_has_car,
                "centre": [home.center_x, home.center_y], "members": h.member_count,
                "stock_days": h.stock_days, "state": h.replenishment_state,
                "failures": h.replenishment_failure_count, "claimer": building(h.supply_store),
                "from": core.households.shops_from_work(hid, &core.agents)
                    .map(|work| if work { "work" } else { "home" }),
                "store": building(if store.is_some() { h.reserved_store_building_id } else { usize::MAX }),
                "leg_m": leg, "claims": std::mem::take(&mut claims[hid]),
                "unclaimed": book.unclaimed_for_tool(hid)}))
        })
        .collect();
    // Since the save was loaded: restock searches from home; every search that scanned for the
    // quickest stores, the stores those timed (`ECON-22` part S); claimers timed for a wait.
    let summary = json!({"households": rows.len(), "day": core.time.day_index, "minute": core.time.minute_of_day,
        "restock_search_work": core.households.restock_search_work,
        // Restock dispatches with the car out with another member (`ECON-37`): [away, waits,
        // walks by the comparison, walks with no free bay at home, walks with no store by car,
        // walks without a return estimate: no driver, no job, no shift, off shift].
        "car_wait_work": core.households.car_wait_work,
        // Restocks given to an adult at work for its way home (`ECON-38`): [requests queued with
        // no one free at home; dispatches with no one free at home, in place of a wait for the
        // car; of both, no store on the way, no sale, reserved; dispatches with no one free at
        // home and the worker gone; workers that left, before their shift end; deliveries with
        // the household car left away from home; searches that scanned, the stores they timed].
        "worker_trip_work": core.households.worker_trip_work.0,
        "car_top_speed": crate::simulation::economy::accessibility::max_speed_for_modes(
            &core.region_graph,
            crate::simulation::network::types::TransitFlags::FOOT
                | crate::simulation::network::types::TransitFlags::CAR,
        )});
    (rows, summary)
}
