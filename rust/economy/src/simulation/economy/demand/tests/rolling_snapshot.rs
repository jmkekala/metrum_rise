// SPDX-License-Identifier: GPL-3.0-or-later

//! The demand snapshot swept over one hour of slots (`SIM-02-I`).

use std::ops::Range;

use super::super::setup::SavedReader;
use super::super::snapshot::{
    DemandSnapshotSweep, SnapshotBuffer, SweepInputs, WorkforceView, connected_road_border_count,
};
use super::super::viability::residential_upgrade_viable;
use super::*;
use crate::simulation::core::scheduler::SLOTS_PER_HOUR;
use crate::simulation::economy::households::{
    REPLENISHMENT_SHOPPING_TO_STORE, affordable_consumer_residents,
};
use crate::simulation::economy::logistics::collect_connected_border_nodes;

// A thousand households over six homes, two shops, a factory and two construction sites,
// with registered handles: each chunk of the hour folds one or two households. Some households
// are displaced, families with elders and children claim transfers, and shoppers carry stock.
fn city() -> (BuildingAllocator, HouseholdSystem) {
    let mut allocator = BuildingAllocator::new();
    let home = register_test_asset(&mut allocator, "rolling_home", ZoneType::Residential);
    let shop = register_test_asset(&mut allocator, "rolling_shop", ZoneType::Commercial);
    let factory = register_test_asset(&mut allocator, "rolling_factory", ZoneType::Industrial);
    for index in 0..6 {
        let mut home = building(ZoneType::Residential, 0.0, 1 + index % 3, 0, home.clone());
        home.is_deserted = index == 5;
        allocator.buildings.push(home);
    }
    allocator
        .buildings
        .push(building(ZoneType::Commercial, 40.0, 0, 1, shop.clone()));
    allocator
        .buildings
        .push(building(ZoneType::Commercial, 15.0, 0, 0, shop.clone()));
    allocator
        .buildings
        .push(building(ZoneType::Industrial, 0.0, 0, 3, factory));
    for (zone_type, asset_id) in [(ZoneType::Residential, home), (ZoneType::Commercial, shop)] {
        let mut site = building(zone_type, 0.0, 0, 0, asset_id);
        site.set_construction_hours_left(4);
        allocator.buildings.push(site);
    }
    let mut households = HouseholdSystem::new();
    for index in 0..1_000_usize {
        let home = if index % 9 == 4 {
            usize::MAX
        } else {
            index % 6
        };
        let members = 1 + (index % 4) as u16;
        let mut household =
            housed_household(home, members, (index % 5) as f32 * 40.0, (index % 3) as f32);
        if index % 5 == 0 && members > 1 {
            household.adult_count -= 1;
            household.elder_count = 1;
        }
        if index % 7 == 0 && household.adult_count > 1 {
            household.adult_count -= 1;
            household.child_count = 1;
        }
        household.employed_adults = household.adult_count.min((index % 3) as u16);
        household.gross_daily_wages = f32::from(household.employed_adults) * 90.0;
        household.unemployment_days_elapsed = (index % 4) as u32;
        if index % 11 == 0 {
            household.replenishment_state = REPLENISHMENT_SHOPPING_TO_STORE;
            household.reserved_amount = 1.5;
        }
        households.households.push(household);
    }
    households.job_funding.capacities = vec![3; allocator.buildings.len()];
    households.job_funding.set_activity(6, 0.75);
    households.job_funding.set_activity(8, 0.5);
    publish(&mut allocator, &households);
    allocator
        .building_handles
        .register_appended(allocator.buildings.len());
    households
        .handles
        .register_appended(households.households.len());
    (allocator, households)
}

// Copies the census onto the buildings, as its publication does (`SIM-02-I`).
fn publish(allocator: &mut BuildingAllocator, households: &HouseholdSystem) {
    let funding = &households.job_funding;
    for (index, building) in allocator.buildings.iter_mut().enumerate() {
        building.funded_job_capacity = funding.capacities.get(index).copied().unwrap_or(0);
        building.funded_activity = funding.activities().get(index).copied().unwrap_or(0.0);
    }
}

// The transfer claims of the first few hundred households exhaust it.
const TREASURY: f64 = 5_000.0;

fn front_bits(sweep: &DemandSnapshotSweep) -> Option<Vec<u8>> {
    sweep.save().front
}

#[test]
fn an_hour_long_sweep_equals_the_whole_city_snapshot() {
    let (allocator, households) = city();
    let graph = graph_with_connected_border();
    let config = load_builtin_demand_config().unwrap();
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    let policy = CityFiscalPolicy::from_runtime_tuning(tuning.as_ref());
    let inputs = SweepInputs {
        allocator: &allocator,
        households: &households,
        config: &config,
        catalog: &catalog,
        tuning: &tuning,
        policy: &policy,
        treasury: TREASURY,
    };
    let hour = 7 * SLOTS_PER_HOUR;
    let mut sweep = DemandSnapshotSweep::default();
    // A sweep that starts mid-hour publishes nothing; the next hour's sweep finishes.
    for slot in hour - SLOTS_PER_HOUR / 3..hour + SLOTS_PER_HOUR - 1 {
        sweep.advance(slot, &inputs);
    }
    assert_eq!(front_bits(&sweep), None);
    sweep.advance(hour + SLOTS_PER_HOUR - 1, &inputs);
    let swept = front_bits(&sweep).expect("a finished sweep publishes its front");

    let front = sweep.take_front(&inputs);
    let composed = composed(&front, &households, &graph, &policy);
    let whole = DailyDemandSnapshot::from_runtime_with_funding(
        &allocator,
        &households,
        &graph,
        &config,
        &catalog,
        &tuning,
        &policy,
        TREASURY,
        &households.job_funding,
    );
    // Handle order is dense order here, and each fold of the whole city is one chunk, so
    // every sum is added in the same order.
    assert_eq!(format!("{composed:?}"), format!("{whole:?}"));
    assert!(!whole.unhoused_workforce.is_empty());
    assert!(whole.open_job_slots > 0 && whole.under_construction_household_slots > 0);
    let [unlimited, ..] = affordable_consumer_residents(
        &households.households,
        &allocator,
        &catalog,
        &tuning,
        &policy,
        f64::MAX,
    );
    let [limited, ..] = affordable_consumer_residents(
        &households.households,
        &allocator,
        &catalog,
        &tuning,
        &policy,
        TREASURY,
    );
    assert!(limited < unlimited, "the treasury runs out during the walk");
    assert_same_occupants(&front, &allocator, &households);
    assert!(front.occupants.household_count(&allocator, 0) > 0);
    // Without new entities, taking the front leaves it as it was.
    sweep.restore_front(front);
    assert_eq!(front_bits(&sweep), Some(swept.clone()));
    // A world without a front builds the same one at once.
    let mut built = DemandSnapshotSweep::default();
    let front = built.take_front(&inputs);
    built.restore_front(front);
    assert_eq!(front_bits(&built), Some(swept.clone()));

    // A sweep that misses a slot is abandoned: the pass keeps the last finished front.
    let changed = changed_households(&households, |index, household| {
        household.budget += index as f32;
    });
    let inputs = SweepInputs {
        households: &changed,
        ..inputs
    };
    let next = hour + SLOTS_PER_HOUR;
    for slot in (next..next + SLOTS_PER_HOUR).filter(|&slot| slot != next + 400) {
        sweep.advance(slot, &inputs);
    }
    assert_eq!(front_bits(&sweep), Some(swept));
}

// Planning composes its snapshot with the workforce of the live city: a hire after the sweep
// took the household and the workplace shows at once, as in a snapshot of the whole city built
// now, while the swept workforce still counts the job open and the adult unemployed. The other
// folds stay as the sweep found each entity.
#[test]
fn the_planned_workforce_follows_a_hire_after_the_sweep() {
    let (mut allocator, mut households) = city();
    // The census published before the hour saw the city as it is.
    households
        .job_funding
        .see_operating_for_test(&allocator.buildings);
    let graph = graph_with_connected_border();
    let config = load_builtin_demand_config().unwrap();
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    let policy = CityFiscalPolicy::from_runtime_tuning(tuning.as_ref());
    let mut sweep = DemandSnapshotSweep::default();
    let inputs = SweepInputs {
        allocator: &allocator,
        households: &households,
        config: &config,
        catalog: &catalog,
        tuning: &tuning,
        policy: &policy,
        treasury: TREASURY,
    };
    for slot in 0..SLOTS_PER_HOUR {
        sweep.advance(slot, &inputs);
    }
    let worker = households
        .households
        .iter()
        .position(|household| {
            crate::simulation::economy::households::household_is_housed(household, &allocator)
                && household.adult_count > household.employed_adults
        })
        .unwrap();
    let workplace = allocator
        .buildings
        .iter()
        .position(|building| {
            building.zone_type == ZoneType::Commercial
                && !building.is_under_construction()
                && building.funded_job_capacity > building.worker_count
        })
        .unwrap();
    households.households[worker].employed_adults += 1;
    allocator.buildings[workplace].worker_count += 1;

    let inputs = SweepInputs {
        allocator: &allocator,
        households: &households,
        config: &config,
        catalog: &catalog,
        tuning: &tuning,
        policy: &policy,
        treasury: TREASURY,
    };
    let front = sweep.take_front(&inputs);
    let whole = DailyDemandSnapshot::from_runtime_with_funding(
        &allocator,
        &households,
        &graph,
        &config,
        &catalog,
        &tuning,
        &policy,
        TREASURY,
        &households.job_funding,
    );
    let mut borders = Vec::new();
    collect_connected_border_nodes(&graph, &mut borders);
    let workforce = |snapshot: &DailyDemandSnapshot| {
        format!(
            "{} {} {} {:?} {:?} {} {} {} {:?}",
            snapshot.existing_unemployed_member_count,
            snapshot.open_job_slots,
            snapshot.move_in_job_slots,
            snapshot.move_in_jobs_schooled,
            snapshot.move_in_wages_per_day,
            snapshot.physical_worker_capacity,
            snapshot.funded_worker_capacity,
            snapshot.open_jobs_unfunded,
            snapshot.unhoused_workforce,
        )
    };
    let compose = |view: &WorkforceView| {
        workforce(&DailyDemandSnapshot::compose(
            &front.totals,
            view,
            &households,
            connected_road_border_count(&graph, &borders),
            &catalog,
            &tuning,
            &policy,
            TREASURY,
        ))
    };
    let mut live = WorkforceView::default();
    live.count_live(&allocator, &households, &catalog, &tuning, &policy);
    assert_eq!(compose(&live), workforce(&whole));
    assert_ne!(
        compose(&WorkforceView::of_totals(&front.totals)),
        workforce(&whole)
    );
}

// ECON-28: the workforce capped a store's funded jobs by the activity floor its hourly phase
// caches, so a pass between a census and that phase missed the store job the census just
// funded, which hiring filled at once.
#[test]
fn a_store_job_the_census_funded_counts_before_the_store_phase() {
    let mut allocator = BuildingAllocator::new();
    let shop = register_test_asset(&mut allocator, "phase_shop", ZoneType::Commercial);
    let mut store = building(ZoneType::Commercial, 0.0, 0, 12, shop);
    // The store's last phase cached 12 of the grocery's 15 jobs; the census since funds 13.
    store.commercial_activity_floor_scale = 0.75;
    store.funded_activity = 0.85;
    store.funded_job_capacity = 13;
    allocator.buildings.push(store);
    let mut households = HouseholdSystem::new();
    households.job_funding.capacities = vec![13];
    households.job_funding.set_activity(0, 0.85);
    households
        .job_funding
        .see_operating_for_test(&allocator.buildings);
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    let policy = CityFiscalPolicy::from_runtime_tuning(tuning.as_ref());
    let mut live = WorkforceView::default();
    live.count_live(&allocator, &households, &catalog, &tuning, &policy);
    let graph = graph_with_connected_border();
    let mut borders = Vec::new();
    collect_connected_border_nodes(&graph, &mut borders);
    let snapshot = DailyDemandSnapshot::compose(
        &Default::default(),
        &live,
        &households,
        connected_road_border_count(&graph, &borders),
        &catalog,
        &tuning,
        &policy,
        TREASURY,
    );
    assert_eq!(snapshot.physical_worker_capacity, 13);
    assert_eq!(snapshot.open_job_slots, 1);
    // A snapshot of the census's own book counts it alike.
    let config = load_builtin_demand_config().unwrap();
    let whole =
        DailyDemandSnapshot::from_runtime(&allocator, &households, &graph, &config, TREASURY);
    assert_eq!(whole.open_job_slots, 1);
}

fn composed(
    front: &SnapshotBuffer,
    households: &HouseholdSystem,
    graph: &RegionGraph,
    policy: &CityFiscalPolicy,
) -> DailyDemandSnapshot {
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    let mut borders = Vec::new();
    collect_connected_border_nodes(graph, &mut borders);
    DailyDemandSnapshot::compose(
        &front.totals,
        &WorkforceView::of_totals(&front.totals),
        households,
        connected_road_border_count(graph, &borders),
        &catalog,
        &tuning,
        policy,
        TREASURY,
    )
}

fn assert_same_occupants(
    front: &SnapshotBuffer,
    allocator: &BuildingAllocator,
    households: &HouseholdSystem,
) {
    let occupants = ResidentialOccupantSnapshot::from_runtime(allocator, households);
    for building_idx in 0..allocator.buildings.len() {
        assert_eq!(
            front.occupants.household_count(allocator, building_idx),
            occupants.household_count(allocator, building_idx)
        );
        for limit in 0..=100 {
            assert_eq!(
                (front.occupants).mean_happiness_at_least(allocator, building_idx, limit),
                occupants.mean_happiness_at_least(allocator, building_idx, limit)
            );
        }
        assert_eq!(
            front
                .occupants
                .min_reserve_days(allocator, building_idx)
                .to_bits(),
            occupants
                .min_reserve_days(allocator, building_idx)
                .to_bits()
        );
        for level in 1..=3 {
            assert_eq!(
                front
                    .occupants
                    .income_allows_level(allocator, building_idx, level),
                occupants.income_allows_level(allocator, building_idx, level)
            );
        }
    }
}

#[test]
fn entities_created_after_the_freeze_count_at_the_next_pass() {
    let (mut allocator, mut households) = city();
    let graph = graph_with_connected_border();
    let config = load_builtin_demand_config().unwrap();
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    let policy = CityFiscalPolicy::from_runtime_tuning(tuning.as_ref());
    let mut sweep = DemandSnapshotSweep::default();
    let advance = |sweep: &mut DemandSnapshotSweep,
                   slots: Range<u64>,
                   allocator: &BuildingAllocator,
                   households: &HouseholdSystem| {
        let inputs = SweepInputs {
            allocator,
            households,
            config: &config,
            catalog: &catalog,
            tuning: &tuning,
            policy: &policy,
            treasury: TREASURY,
        };
        for slot in slots {
            sweep.advance(slot, &inputs);
        }
    };
    advance(&mut sweep, 0..500, &allocator, &households);
    // A shop opens and a family arrives in new handle slots during the sweep.
    let shop = allocator.buildings[6].clone();
    allocator.buildings.push(shop);
    allocator
        .building_handles
        .register_appended(allocator.buildings.len());
    households
        .households
        .push(housed_household(2, 3, 80.0, 1.0));
    households
        .handles
        .register_appended(households.households.len());
    households.job_funding.capacities.push(3);
    publish(&mut allocator, &households);
    advance(&mut sweep, 500..SLOTS_PER_HOUR, &allocator, &households);

    let inputs = SweepInputs {
        allocator: &allocator,
        households: &households,
        config: &config,
        catalog: &catalog,
        tuning: &tuning,
        policy: &policy,
        treasury: TREASURY,
    };
    let front = sweep.take_front(&inputs);
    let whole = DailyDemandSnapshot::from_runtime_with_funding(
        &allocator,
        &households,
        &graph,
        &config,
        &catalog,
        &tuning,
        &policy,
        TREASURY,
        &households.job_funding,
    );
    assert_eq!(
        format!("{:?}", composed(&front, &households, &graph, &policy)),
        format!("{whole:?}")
    );
    assert_same_occupants(&front, &allocator, &households);
    // The new entities are folded once.
    sweep.restore_front(front);
    let topped_up = sweep.save().front;
    let front = sweep.take_front(&inputs);
    sweep.restore_front(front);
    assert_eq!(sweep.save().front, topped_up);
}

// A copy of `households`' records and handles with `change` applied; the sweeps keep reading
// the original census.
fn changed_households(
    households: &HouseholdSystem,
    mut change: impl FnMut(usize, &mut Household),
) -> HouseholdSystem {
    let mut changed = HouseholdSystem::new();
    changed.households = households.households.clone();
    for (index, household) in changed.households.iter_mut().enumerate() {
        change(index, household);
    }
    changed.handles = households.handles.clone();
    changed
}

#[test]
fn a_saved_sweep_continues_identically() {
    let (allocator, households) = city();
    let config = load_builtin_demand_config().unwrap();
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    let policy = CityFiscalPolicy::from_runtime_tuning(tuning.as_ref());
    let inputs = SweepInputs {
        allocator: &allocator,
        households: &households,
        config: &config,
        catalog: &catalog,
        tuning: &tuning,
        policy: &policy,
        treasury: TREASURY,
    };
    let mut sweep = DemandSnapshotSweep::default();
    // A finished sweep, then part of the next with the treasury already drawn down.
    for slot in 0..SLOTS_PER_HOUR + 523 {
        sweep.advance(slot, &inputs);
    }
    let saved = sweep.save();
    assert!(saved.front.is_some() && saved.sweep.is_some());
    let mut restored = DemandSnapshotSweep::restore(&saved).unwrap();
    assert_eq!(restored.save(), saved);
    // The rest of the hour reads a changed city and treasury in both.
    let changed = changed_households(&households, |index, household| {
        if index % 3 == 0 {
            household.gross_daily_wages += 25.0;
            household.home_building_id = 4;
        }
    });
    let inputs = SweepInputs {
        households: &changed,
        treasury: 0.0,
        ..inputs
    };
    for slot in SLOTS_PER_HOUR + 523..2 * SLOTS_PER_HOUR {
        sweep.advance(slot, &inputs);
        restored.advance(slot, &inputs);
    }
    let finished = sweep.save();
    assert_ne!(finished.front, saved.front);
    assert_eq!(finished.sweep, None);
    assert_eq!(restored.save(), finished);

    let mut corrupt = saved.clone();
    corrupt.front.as_mut().unwrap().pop();
    assert!(DemandSnapshotSweep::restore(&corrupt).is_err());
}

// A census rebuilt mid-hour, by a load or a policy change, replaces the live operation book but
// not the copies the published census left on the buildings, which the sweep folds (`SIM-02-I`).
#[test]
fn a_census_rebuilt_mid_hour_leaves_the_sweep_unchanged() {
    let (allocator, households) = city();
    let config = load_builtin_demand_config().unwrap();
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    let policy = CityFiscalPolicy::from_runtime_tuning(tuning.as_ref());
    let inputs = SweepInputs {
        allocator: &allocator,
        households: &households,
        config: &config,
        catalog: &catalog,
        tuning: &tuning,
        policy: &policy,
        treasury: TREASURY,
    };
    // The same households with an empty live census.
    let rebuilt = changed_households(&households, |_, _| {});
    assert!(rebuilt.job_funding.capacities.is_empty());
    let rebuilt_inputs = SweepInputs {
        households: &rebuilt,
        ..inputs
    };
    let (mut sweep, mut other) = (
        DemandSnapshotSweep::default(),
        DemandSnapshotSweep::default(),
    );
    for slot in 0..SLOTS_PER_HOUR {
        sweep.advance(slot, &inputs);
        other.advance(
            slot,
            if slot < SLOTS_PER_HOUR / 2 {
                &inputs
            } else {
                &rebuilt_inputs
            },
        );
    }
    assert!(sweep.save().front.is_some());
    assert_eq!(sweep.save(), other.save());
}

#[test]
fn a_whole_hour_pass_plans_on_the_current_city_instead_of_an_old_front() {
    let mut allocator = BuildingAllocator::new();
    let home = register_test_asset(&mut allocator, "rolling_vacant_home", ZoneType::Residential);
    let mut households = HouseholdSystem::new();
    let graph = graph_with_connected_border();
    let profiles = empty_zoning();
    let mut demand = DemandSystem::new();
    let policy = CityFiscalPolicy::from_runtime_tuning(demand.runtime_tuning());
    // A front swept over an hour of a city without homes.
    for slot in 0..SLOTS_PER_HOUR {
        demand.advance_snapshot_sweep(slot, &allocator, &households, &policy, 1_000.0);
    }
    assert!(demand.saved_snapshot_sweep().front.is_some());
    for _ in 0..2 {
        allocator
            .buildings
            .push(building(ZoneType::Residential, 0.0, 0, 0, home.clone()));
    }
    demand.run_hourly_pass(&allocator, &mut households, &graph, WorldConfig::default().zone_cell_m, &profiles, 1_000.0);
    let vacant = demand.last_admission_diagnostics.vacant_household_slots;
    assert!(vacant > 0);
    let config = load_builtin_demand_config().unwrap();
    assert_eq!(
        vacant,
        DailyDemandSnapshot::from_runtime(&allocator, &households, &graph, &config, 1_000.0)
            .vacant_household_slots
    );
}

// ECON-40: a building's income bit stays only while every household in it passes the level.
#[test]
fn one_household_below_a_level_clears_its_buildings_income_bit() {
    let mut allocator = BuildingAllocator::new();
    let home = register_test_asset(&mut allocator, "income_home", ZoneType::Residential);
    for _ in 0..2 {
        allocator
            .buildings
            .push(building(ZoneType::Residential, 0.0, 2, 0, home.clone()));
    }
    let mut households = HouseholdSystem::new();
    for (home, wages) in [(0, 180.0), (0, 100.0), (1, 180.0), (1, 60.0)] {
        let mut household = housed_household(home, 1, 1_000.0, 3.0);
        household.gross_daily_wages = wages;
        households.households.push(household);
    }
    let occupants = ResidentialOccupantSnapshot::from_runtime(&allocator, &households);
    let levels =
        |home| [1, 2, 3].map(|level| occupants.income_allows_level(&allocator, home, level));
    assert_eq!(levels(0), [true, true, false]);
    assert_eq!(levels(1), [true, false, false]);
}

// CIV-09: a game saved between two folds plans the upgrades of the town that went on, with a home
// on each side of the limit of each level. The scores that change after the save are folded by
// both, and those folded before it come from the save alone.
#[test]
fn a_save_between_two_folds_keeps_which_homes_rise() {
    let mut allocator = BuildingAllocator::new();
    let assets = [1, 2, 3].map(|level| {
        let id = format!("rising_{level}");
        register_family_asset(&mut allocator, &id, ZoneType::Residential, None, level)
    });
    // Mean of the first three families, folded before the save, and of the last three, after it.
    let homes = [(1, [30, 50]), (1, [30, 49]), (2, [40, 60]), (2, [40, 59])];
    let mut households = HouseholdSystem::new();
    for (level, _) in homes {
        let mut home = building(ZoneType::Residential, 0.0, 6, 0, assets[level - 1].clone());
        home.level = level as u8;
        allocator.buildings.push(home);
    }
    for family in 0..6 {
        for (home, (_, means)) in homes.iter().enumerate() {
            let mut household = housed_household(home, 1, 50_000.0, 3.0);
            household.gross_daily_wages = 500.0;
            household.happiness.score = means[family / 3];
            households.households.push(household);
        }
    }
    allocator.building_handles.register_appended(allocator.buildings.len());
    households.handles.register_appended(households.households.len());
    // Every family folded before the save is as unhappy as can be after it.
    let later = changed_households(&households, |index, household| {
        if index < 12 {
            household.happiness.score = 0;
        }
    });
    let config = load_builtin_demand_config().unwrap();
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    let policy = CityFiscalPolicy::from_runtime_tuning(tuning.as_ref());
    let inputs = SweepInputs {
        allocator: &allocator,
        households: &households,
        config: &config,
        catalog: &catalog,
        tuning: &tuning,
        policy: &policy,
        treasury: TREASURY,
    };
    let after = SweepInputs { households: &later, ..inputs };
    let rising = |sweep: &mut DemandSnapshotSweep| -> Vec<usize> {
        let front = sweep.take_front(&after);
        let rising = (0..homes.len())
            .filter(|&home| {
                let next = &assets[homes[home].0];
                residential_upgrade_viable(&allocator, &tuning, &front.occupants, home, next)
            })
            .collect();
        sweep.restore_front(front);
        rising
    };
    let mut went_on = DemandSnapshotSweep::default();
    for slot in 0..SLOTS_PER_HOUR / 2 {
        went_on.advance(slot, &inputs);
    }
    let mut loaded = DemandSnapshotSweep::restore(&went_on.save()).unwrap();
    for sweep in [&mut went_on, &mut loaded] {
        for slot in SLOTS_PER_HOUR / 2..SLOTS_PER_HOUR {
            sweep.advance(slot, &after);
        }
        assert_eq!(rising(sweep), [0, 2]);
    }
    assert_eq!(loaded.save(), went_on.save());
    // A save of the finished front, too.
    let mut loaded = DemandSnapshotSweep::restore(&went_on.save()).unwrap();
    assert_eq!(rising(&mut loaded), [0, 2]);
}

// ECON-40: the income bits are part of the saved front, back and planning workforce.
#[test]
fn saved_snapshots_keep_the_income_bits() {
    let (allocator, mut households) = city();
    let config = load_builtin_demand_config().unwrap();
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    let policy = CityFiscalPolicy::from_runtime_tuning(tuning.as_ref());
    let inputs = SweepInputs {
        allocator: &allocator,
        households: &households,
        config: &config,
        catalog: &catalog,
        tuning: &tuning,
        policy: &policy,
        treasury: TREASURY,
    };
    let mut sweep = DemandSnapshotSweep::default();
    for slot in 0..SLOTS_PER_HOUR {
        sweep.advance(slot, &inputs);
    }
    let mut restored = DemandSnapshotSweep::restore(&sweep.save()).unwrap();
    let graph = graph_with_connected_border();
    let bits = |front: &SnapshotBuffer| -> Vec<u8> {
        composed(front, &households, &graph, &policy)
            .unhoused_workforce
            .iter()
            .map(|family| family.income_levels)
            .collect()
    };
    let front = restored.take_front(&inputs);
    let folded = bits(&front);
    assert_eq!(folded, bits(&sweep.take_front(&inputs)));
    assert!(
        folded.contains(&0b0010) && folded.contains(&0b0110),
        "{folded:?}"
    );
    assert_same_occupants(&front, &allocator, &households);

    let view = WorkforceView::of_totals(&front.totals);
    let mut saved = Vec::new();
    view.write_saved(&mut saved);
    let mut resaved = Vec::new();
    WorkforceView::read_saved(&mut SavedReader { rest: &saved })
        .unwrap()
        .write_saved(&mut resaved);
    assert_eq!(resaved, saved);

    // The adults without a job by schooling are saved with a held setup (`ECON-35`).
    let idle = households
        .households
        .iter_mut()
        .find(|household| household.adult_count > household.employed_adults)
        .unwrap();
    idle.unemployed_schooled = [0, 1];
    let mut held = WorkforceView::default();
    held.count_live(&allocator, &households, &catalog, &tuning, &policy);
    let (mut saved, mut resaved) = (Vec::new(), Vec::new());
    held.write_saved(&mut saved);
    let read = WorkforceView::read_saved(&mut SavedReader { rest: &saved }).unwrap();
    read.write_saved(&mut resaved);
    assert_eq!(resaved, saved);
    idle_households(&mut households);
    held.count_live(&allocator, &households, &catalog, &tuning, &policy);
    let mut unschooled = Vec::new();
    held.write_saved(&mut unschooled);
    assert_ne!(unschooled, saved);
}

// Takes every household's schooling away.
fn idle_households(households: &mut HouseholdSystem) {
    for household in &mut households.households {
        household.unemployed_schooled = [0; 2];
    }
}

// ECON-52: the eleven households of the ECON-40 table, with reserves for any level, reach level
// 2 or higher seven times and level 3 twice. They wait only in a building of several homes, for
// the level above it, and only with that level's reserves.
#[test]
fn families_waiting_for_a_better_home_are_counted_by_level() {
    let mut allocator = BuildingAllocator::new();
    let shared = register_test_asset(&mut allocator, "waiting_shared", ZoneType::Residential);
    let mut manifest = allocator.registry.get(&shared).unwrap().manifest.clone();
    manifest.asset_id = "waiting_single".to_owned();
    manifest.building.as_mut().unwrap().household_capacity = Some(1);
    allocator.registry.register("test", manifest, String::new());
    let single = "test:waiting_single".to_owned();
    // Homes of one and of six at each level; the level 2 and 3 shared ones have 4 and 5 vacant.
    for (level, asset, occupancy) in [
        (1, &shared, 6),
        (2, &shared, 2),
        (3, &shared, 1),
        (1, &single, 1),
        (2, &single, 1),
        (3, &single, 1),
    ] {
        let mut home = building(ZoneType::Residential, 0.0, occupancy, 0, asset.clone());
        home.level = level;
        allocator.buildings.push(home);
    }
    for (level, asset) in [(1, &shared), (2, &shared), (3, &single)] {
        let mut site = building(ZoneType::Residential, 0.0, 0, 0, asset.clone());
        site.level = level;
        site.set_construction_hours_left(4);
        allocator.buildings.push(site);
    }
    let mut left = building(ZoneType::Residential, 0.0, 0, 0, shared.clone());
    left.level = 2;
    left.is_deserted = true;
    allocator.buildings.push(left);

    let config = load_builtin_demand_config().unwrap();
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    let policy = CityFiscalPolicy::from_runtime_tuning(tuning.as_ref());
    let graph = graph_with_connected_border();
    for (home, budget, waiting) in [
        (0, 10_000.0, [7, 0]),
        (1, 10_000.0, [0, 2]),
        (2, 10_000.0, [0, 0]),
        (3, 10_000.0, [0, 0]),
        (4, 10_000.0, [0, 0]),
        (5, 10_000.0, [0, 0]),
        (usize::MAX, 10_000.0, [0, 0]),
        (0, 10.0, [0, 0]),
    ] {
        let mut households = HouseholdSystem::new();
        for (adults, children, wages) in [
            (1, 0, 90.0),
            (1, 0, 60.0),
            (2, 0, 180.0),
            (2, 0, 90.0),
            (2, 2, 180.0),
            (1, 0, 125.0),
            (2, 2, 250.0),
            (1, 0, 180.0),
            (2, 0, 270.0),
            (2, 0, 360.0),
            (2, 2, 360.0),
        ] {
            let mut family = housed_household(home, adults + children, budget, 0.0);
            family.adult_count = adults;
            family.child_count = children;
            family.gross_daily_wages = wages;
            households.households.push(family);
        }
        let inputs = SweepInputs {
            allocator: &allocator,
            households: &households,
            config: &config,
            catalog: &catalog,
            tuning: &tuning,
            policy: &policy,
            treasury: TREASURY,
        };
        let mut sweep = DemandSnapshotSweep::default();
        for slot in 0..SLOTS_PER_HOUR {
            sweep.advance(slot, &inputs);
        }
        let mut loaded = DemandSnapshotSweep::restore(&sweep.save()).unwrap();
        let swept = sweep.take_front(&inputs).totals.home_levels();
        assert_eq!(swept.waiting, waiting, "home {home}, budget {budget}");
        assert_eq!((swept.free, swept.building), ([4, 5], [6, 1]));
        assert_eq!(loaded.take_front(&inputs).totals.home_levels(), swept);
        let whole =
            DailyDemandSnapshot::from_runtime(&allocator, &households, &graph, &config, TREASURY);
        assert_eq!(whole.home_levels, swept);
    }
}

// ECON-52: a queued home counts in building at its asset's level, until its entry is consumed.
#[test]
fn queued_homes_count_as_in_building_at_their_level() {
    let mut allocator = BuildingAllocator::new();
    let homes = [1, 2, 3].map(|level| {
        let id = format!("queued_home_{level}");
        register_family_asset(&mut allocator, &id, ZoneType::Residential, None, level)
    });
    let (_, book) = parcel_run_both_sides(&graph_with_connected_border(), ZoneType::Residential);
    let land = free_land(&book, ZoneType::Residential);
    let actions: Vec<_> = (homes.into_iter().zip(land))
        .map(|(asset_id, parcel_id)| DemandSpawnAction {
            parcel_id,
            asset_id,
        })
        .collect();
    let mut demand = DemandSystem::new();
    set_queued_on(
        &mut demand,
        &allocator,
        &book,
        0,
        (actions.iter().zip(1..)).map(|(action, due)| (due, ZoneType::Residential, action)),
    );
    assert_eq!(demand.queued_construction.len(), 3);
    let reserved = |demand: &DemandSystem| {
        let mut snapshot = vacant_admission_snapshot();
        snapshot.home_levels.building = [2, 0];
        snapshot.reserve_queued_construction(&demand.runtime_catalog, &demand.queued_construction);
        snapshot.home_levels.building
    };
    assert_eq!(reserved(&demand), [8, 6]);
    demand.retire_queued_construction(2, actions[2].parcel_id);
    assert_eq!(reserved(&demand), [8, 0]);
}

// `ECON-67`: residents and affordable baskets fold by home class, a service bought from level 2
// on reads its class for its demand and its gap, and a sweep saved in mid-hour folds the same
// front.
#[test]
fn a_gated_services_demand_counts_the_residents_of_its_level() {
    use crate::simulation::economy::definitions::{compile_test_catalog, gated_service_town_source};
    let mut allocator = BuildingAllocator::new();
    let home = register_test_asset(&mut allocator, "classes_home", ZoneType::Residential);
    let mut households = HouseholdSystem::new();
    for (index, level) in [1, 1, 2, 3, 2].into_iter().enumerate() {
        let mut building = building(ZoneType::Residential, 0.0, 1, 0, home.clone());
        building.level = level;
        allocator.buildings.push(building);
        let mut family = housed_household(index, 2, 1_000.0, 0.0);
        family.employed_adults = 2;
        family.gross_daily_wages = 1_000.0;
        households.households.push(family);
    }
    let config = load_builtin_demand_config().unwrap();
    let catalog = compile_test_catalog(&gated_service_town_source()).unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    let policy = CityFiscalPolicy::from_runtime_tuning(tuning.as_ref());
    let inputs = SweepInputs {
        allocator: &allocator,
        households: &households,
        config: &config,
        catalog: &catalog,
        tuning: &tuning,
        policy: &policy,
        treasury: TREASURY,
    };
    let mut sweep = DemandSnapshotSweep::default();
    let mut loaded = DemandSnapshotSweep::default();
    for slot in 0..SLOTS_PER_HOUR {
        if slot == SLOTS_PER_HOUR / 2 {
            loaded = DemandSnapshotSweep::restore(&sweep.save()).unwrap();
        }
        sweep.advance(slot, &inputs);
        loaded.advance(slot, &inputs);
    }
    assert_eq!(sweep.save(), loaded.save());
    let front = sweep.take_front(&inputs);
    let snapshot = DailyDemandSnapshot::compose(
        &front.totals,
        &WorkforceView::of_totals(&front.totals),
        &households,
        1,
        &catalog,
        &tuning,
        &policy,
        TREASURY,
    );
    let resource = |id: &str| catalog.resource_runtime_id_for_id(id).unwrap();
    for (id, demand) in [("leisure", 6.0 * 0.2), ("personal_services", 10.0 * 0.10)] {
        assert_eq!(snapshot.output_absorption.unmet_units(resource(id)), demand, "{id}");
        assert_eq!(
            crate::simulation::economy::resource_totals::resource_amount(
                &snapshot.committed_unmet_commercial_consumer_demand_by_resource,
                resource(id),
            ),
            demand,
            "{id}"
        );
    }
    // An arrival's home is of level 1: its store labour counts no gated service.
    let shipped = compile_test_catalog(
        &crate::simulation::economy::definitions::fixture_profiles_source(),
    )
    .unwrap();
    assert_eq!(
        crate::simulation::economy::demand::workforce::resident_store_labor(&catalog),
        crate::simulation::economy::demand::workforce::resident_store_labor(&shipped)
    );
}
