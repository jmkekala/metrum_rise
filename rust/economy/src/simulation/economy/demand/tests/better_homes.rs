// SPDX-License-Identifier: GPL-3.0-or-later

//! Homes for the families that wait for a better one (`ECON-52` round U2): when growth builds
//! them, that they do not fall while families wait, and that arrivals are offered none.

use super::super::admission::HouseholdAdmissionBudget;
use super::super::snapshot::HomeLevelCounts;
use super::super::spawn_need::incoming_household_need;
use super::super::viability::{residential_downgrade_viable, residential_upgrade_viable};
use super::super::workforce::WorkforceReservations;
use super::*;
use crate::simulation::buildings::allocator::BuildingSiteEnvironment;
use crate::simulation::terrain::TerrainSystem;

// Test homes of levels 1 to 3, each building six homes.
fn homes_of_three_levels(allocator: &mut BuildingAllocator) -> [String; 3] {
    [1, 2, 3].map(|level| {
        let id = format!("home_level_{level}");
        register_family_asset(allocator, &id, ZoneType::Residential, None, level)
    })
}

// The levels of the homes one planning hour builds on `book`, in plan order, for families and
// homes `home_levels` in a city without open jobs that keeps one of its `vacant` homes free.
fn levels_built(home_levels: HomeLevelCounts, vacant: u32, book: Option<&ParcelBook>) -> Vec<u8> {
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    let mut allocator = BuildingAllocator::new();
    homes_of_three_levels(&mut allocator);
    let graph = graph_with_connected_border();
    let mut surface = RoadbedSystem::new(512.0);
    surface.compile_dirty(&graph);
    let mut snapshot = vacant_admission_snapshot();
    snapshot.vacant_household_slots = vacant;
    snapshot.home_levels = home_levels;
    snapshot.under_construction_household_slots = home_levels.building.iter().sum();
    snapshot.open_job_slots = 0;
    snapshot.move_in_job_slots = 0;
    snapshot.output_absorption = OutputAbsorptionContext::empty(catalog.resource_count());
    let mut demand = DemandSystem::new();
    demand.plan_hour_for_test(
        &allocator,
        &graph,
        WorldConfig::default().zone_cell_m,
        &empty_zoning(),
        &snapshot,
        &Default::default(),
        &catalog,
        &tuning,
        &CityFiscalPolicy::default(),
        &ResidentialOccupantSnapshot::from_runtime(&allocator, &HouseholdSystem::new()),
        1.0 / 24.0,
        BuildingSiteEnvironment {
            road_surface: &surface,
            terrain: &TerrainSystem::new(4, 4),
            parcels: book,
        },
        |_: LandId, _: &str| Some(tuning.logistics.dispatch_fee_currency),
    );
    let spawns = &demand.building_actions.residential.spawns;
    let mut lands: Vec<_> = spawns.iter().map(|home| home.parcel_id).collect();
    lands.sort_unstable();
    lands.dedup();
    assert_eq!(lands.len(), spawns.len(), "one home a lot");
    (spawns.iter())
        .map(|home| allocator.registry.get(&home.asset_id).unwrap())
        .map(|entry| entry.manifest.building.as_ref().unwrap().level)
        .collect()
}

// ECON-52: a home building of a level is built when the families that lack a home of it fill it,
// the highest level first. The lots left over go to the first level's need, less the first-level
// homes the families moving to the second level free.
#[test]
fn growth_builds_a_better_home_only_for_the_families_that_fill_it() {
    let graph = graph_with_connected_border();
    let (_, book) = parcel_run_both_sides(&graph, ZoneType::Residential);
    assert_eq!(free_land(&book, ZoneType::Residential).len(), 4);
    for (waiting, free, building, vacant, expected) in [
        ([0, 0], [0, 0], [0, 0], 10, vec![]),
        ([6, 0], [0, 0], [0, 0], 10, vec![2]),
        ([5, 0], [0, 0], [0, 0], 10, vec![]),
        ([11, 0], [0, 0], [0, 0], 10, vec![2]),
        ([12, 0], [0, 0], [0, 0], 10, vec![2, 2]),
        ([6, 6], [0, 0], [0, 0], 10, vec![3, 2]),
        ([6, 0], [1, 0], [0, 0], 10, vec![]),
        ([12, 0], [0, 0], [6, 0], 10, vec![2]),
        ([6, 0], [0, 6], [0, 6], 10, vec![2]),
        ([5, 0], [0, 0], [0, 0], 0, vec![1]),
        ([6, 0], [0, 0], [0, 0], 0, vec![2]),
        ([6, 0], [0, 0], [6, 0], 0, vec![]),
        ([6, 0], [6, 0], [0, 0], 6, vec![]),
        ([0, 6], [0, 0], [0, 0], 0, vec![3, 1]),
        ([0, 6], [0, 0], [0, 6], 0, vec![1]),
        ([0, 0], [6, 0], [0, 0], 6, vec![1]),
    ] {
        let home_levels = HomeLevelCounts {
            waiting,
            free,
            building,
        };
        // The first level's need is the home kept free: none with 10 vacant, one with none.
        let built = levels_built(home_levels, vacant, Some(&book));
        assert_eq!(built, expected, "{home_levels:?}, {vacant} vacant");
        assert!(
            levels_built(home_levels, vacant, None).is_empty(),
            "no land, no home"
        );
    }
}

// CIV-09: a home building rises to level 2 from a mean happiness of its families of 40, to level 3
// from 50, beside the tests of money and occupancy; the limit does not concern an empty one.
#[test]
fn a_home_rises_only_when_its_families_are_happy_enough_on_average() {
    let mut tuning = (*load_runtime_economy_tuning().unwrap()).clone();
    let mut allocator = BuildingAllocator::new();
    let assets = homes_of_three_levels(&mut allocator);
    for level in [1, 2] {
        let mut home = building(ZoneType::Residential, 0.0, 6, 0, assets[level - 1].clone());
        home.level = level as u8;
        allocator.buildings.push(home);
    }
    let rises = |allocator: &BuildingAllocator, tuning: &_, from: usize, wages: f32, scores: &[u8]| {
        let mut households = HouseholdSystem::new();
        for &score in scores {
            let mut family = housed_household(from - 1, 1, 50_000.0, 3.0);
            family.gross_daily_wages = wages;
            family.happiness.score = score;
            households.households.push(family);
        }
        let occupants = ResidentialOccupantSnapshot::from_runtime(allocator, &households);
        residential_upgrade_viable(allocator, tuning, &occupants, from - 1, &assets[from])
    };
    let start = tuning.happiness.start;
    for (from, scores, expected) in [
        (1, [40; 6], true),
        (1, [40, 40, 40, 40, 40, 39], false),
        // One very unhappy family among content ones, and among families just at the limit.
        (1, [0, 48, 48, 48, 48, 48], true),
        (1, [0, 48, 48, 48, 48, 47], false),
        (2, [50; 6], true),
        (2, [50, 50, 50, 50, 50, 49], false),
        (2, [0, 60, 60, 60, 60, 60], true),
        (2, [40; 6], false),
        // Families without a day of their own yet.
        (1, [start; 6], true),
        (2, [start; 6], true),
    ] {
        let rises = rises(&allocator, &tuning, from, 500.0, &scores);
        assert_eq!(rises, expected, "from level {from}, {scores:?}");
    }
    assert!(!rises(&allocator, &tuning, 1, 0.0, &[100; 6]), "happiness buys no home");
    for home in &mut allocator.buildings {
        home.occupancy = 0;
    }
    // The shipped occupancy test holds an empty building; without that test it rises.
    assert!(!rises(&allocator, &tuning, 1, 0.0, &[]));
    tuning.viability.residential_min_occupancy_ratio_for_upgrade = vec![0.0; 3];
    assert!(rises(&allocator, &tuning, 1, 0.0, &[]));
}

// ECON-52: an empty home building stays at its level while families wait for that level.
#[test]
fn a_new_better_home_does_not_fall_while_families_wait_for_it() {
    let tuning = load_runtime_economy_tuning().unwrap();
    let mut allocator = BuildingAllocator::new();
    for (asset, level) in homes_of_three_levels(&mut allocator).into_iter().zip(1..) {
        let mut home = building(ZoneType::Residential, 0.0, 0, 0, asset);
        home.level = level;
        allocator.buildings.push(home);
    }
    let occupants = ResidentialOccupantSnapshot::from_runtime(&allocator, &HouseholdSystem::new());
    for (waiting, level_2, level_3) in [
        ([0, 0], true, true),
        ([1, 0], false, true),
        ([0, 1], true, false),
    ] {
        let home_levels = HomeLevelCounts {
            waiting,
            ..Default::default()
        };
        let falls = |index| {
            residential_downgrade_viable(&allocator, &tuning, &occupants, &home_levels, index)
        };
        assert_eq!([falls(1), falls(2)], [level_2, level_3], "{waiting:?}");
    }
}

// ECON-52: arrivals are offered first-level homes only, alike by admission's cursor, the
// housing need's walk of its offers and the workforce calendar, whose ready and future homes
// above the first level supply no arriving worker.
#[test]
fn arrivals_are_offered_no_vacant_better_home() {
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    let policy = CityFiscalPolicy::default();
    let mut allocator = BuildingAllocator::new();
    let assets = homes_of_three_levels(&mut allocator);
    for (level, occupancy) in [(2, 0), (1, 2), (3, 1), (1, 6), (2, 5), (1, 0)] {
        let asset = assets[usize::from(level) - 1].clone();
        let mut home = building(ZoneType::Residential, 0.0, occupancy, 0, asset);
        home.level = level;
        allocator.buildings.push(home);
    }
    allocator.seed_applicants_by_index_for_test();
    allocator.rebuild_zone_index();
    // Vacancies: 0, 1, 2, 4, 5; admission reaches 1 and 5, around the list.
    let offered: Vec<_> = (0..6)
        .map(|cursor| allocator.arrival_vacancy(cursor))
        .collect();
    let [one, five] = [Some((1, 1)), Some((4, 5))];
    assert_eq!(offered, [one, one, five, five, five, one]);

    let mut snapshot = vacant_admission_snapshot();
    snapshot.output_absorption = OutputAbsorptionContext::empty(catalog.resource_count());
    snapshot.vacant_household_slots = 22;
    snapshot.home_levels.free = [7, 5];
    assert_eq!(snapshot.arrival_household_slots(), 10);
    let config = load_builtin_demand_config().unwrap();
    let budget = HouseholdAdmissionBudget::from_snapshot(&snapshot, &config);
    let need = |allocator: &BuildingAllocator| {
        incoming_household_need(&snapshot, allocator, &budget, &policy, 0, &[], &Default::default())
    };
    let ready = |allocator: &BuildingAllocator| {
        let mut calendar = WorkforceReservations::default();
        calendar.reset(
            allocator,
            &catalog,
            &tuning,
            &snapshot,
            &[],
            0,
            None,
            |_| false,
        );
        calendar.reserve_existing();
        (
            calendar.unreserved_ready_homes(),
            calendar.can_claim(200, [1, 0, 0]),
        )
    };
    assert!(need(&allocator) > 0);
    let (homes, workers) = ready(&allocator);
    assert!(homes <= 10 && workers, "{homes} ready homes");

    // Without the first-level homes the same vacancies house no arrival, ready or in building.
    for home in &mut allocator.buildings {
        if home.level == 1 {
            home.occupancy = 6;
        }
    }
    let mut site = building(ZoneType::Residential, 0.0, 0, 0, assets[1].clone());
    site.level = 2;
    site.set_construction_hours_left(4);
    allocator.buildings.push(site);
    allocator.rebuild_zone_index();
    assert_eq!(allocator.arrival_vacancy(0), None);
    assert_eq!((need(&allocator), ready(&allocator)), (0, (0, false)));
}
