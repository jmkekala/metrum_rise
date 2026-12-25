// SPDX-License-Identifier: GPL-3.0-or-later

//! The need for homes of a city with no room left (`UI-21`): the open jobs still ask for
//! families, nothing is built for them, and every other city's need is as it was.

use super::super::admission::HouseholdAdmissionBudget;
use super::super::spawn_need::incoming_household_need;
use super::*;
use crate::simulation::buildings::allocator::BuildingSiteEnvironment;
use crate::simulation::terrain::TerrainSystem;
use crate::debug::work::{self, Work};

// A connected town of `full` home buildings of six, all taken by working couples, beside
// `employers` workplaces of four open funded jobs each. No land is zoned.
fn full_town(full: usize, employers: usize) -> (BuildingAllocator, HouseholdSystem) {
    let mut allocator = BuildingAllocator::new();
    let home = register_test_asset(&mut allocator, "home", ZoneType::Residential);
    let employer = register_test_asset(&mut allocator, "employer", ZoneType::Industrial);
    let mut households = HouseholdSystem::new();
    for index in 0..full {
        (allocator.buildings).push(building(ZoneType::Residential, 0.0, 6, 0, home.clone()));
        for _ in 0..6 {
            let mut couple = housed_household(index, 2, 1_000.0, 3.0);
            couple.employed_adults = 2;
            households.households.push(couple);
        }
    }
    for _ in 0..employers {
        (allocator.buildings).push(building(ZoneType::Industrial, 0.0, 0, 0, employer.clone()));
    }
    households.job_funding.capacities = vec![0; full];
    households.job_funding.capacities.extend(vec![4; employers]);
    allocator.seed_applicants_by_index_for_test();
    allocator.rebuild_zone_index();
    (allocator, households)
}

// Plans one hour of the town, with its jobs and homes as they stand.
fn plan_hour(
    allocator: &BuildingAllocator,
    households: &HouseholdSystem,
    graph: &RegionGraph,
) -> (DemandSystem, DailyDemandSnapshot) {
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    let config = load_builtin_demand_config().unwrap();
    let snapshot =
        DailyDemandSnapshot::from_runtime(allocator, households, graph, &config, 100_000.0);
    let mut surface = RoadbedSystem::new(512.0);
    surface.compile_dirty(graph);
    let mut demand = DemandSystem::new();
    demand.admission_budget = HouseholdAdmissionBudget::from_snapshot(&snapshot, &config);
    demand.plan_hour_for_test(
        allocator,
        graph,
        WorldConfig::default().zone_cell_m,
        &empty_zoning(),
        &snapshot,
        &households.job_funding,
        &catalog,
        &tuning,
        &CityFiscalPolicy::from_runtime_tuning(&tuning),
        &ResidentialOccupantSnapshot::from_runtime(allocator, households),
        1.0 / 24.0,
        BuildingSiteEnvironment {
            road_surface: &surface,
            terrain: &TerrainSystem::new(4, 4),
            parcels: None,
        },
        |_: LandId, _: &str| Some(tuning.logistics.dispatch_fee_currency),
    );
    (demand, snapshot)
}

#[test]
fn a_full_city_without_free_land_still_needs_homes_for_its_open_jobs() {
    let (allocator, households) = full_town(2, 5);
    let walked = || {
        [Work::HousingNeedOffers, Work::HousingNeedBoundHits]
            .map(|counter| work::snapshot()[counter as usize])
    };
    let before = walked();
    let (demand, snapshot) = plan_hour(&allocator, &households, &graph_with_connected_border());
    let after = walked();
    let homes = demand.last_building_action_diagnostics.residential;
    let need = demand.last_admission_diagnostics.incoming_household_need;
    let jobs = snapshot.move_in_job_slots;
    let [offers, bound_hits] = [after[0] - before[0], after[1] - before[1]];
    eprintln!("HOMES_NEEDED {jobs} jobs: {need} homes, {offers} offers, {bound_hits} bound hits");
    assert_eq!((homes.sites.free_lots, homes.spawn_candidates, homes.homes), (0, 0, 12));
    assert_eq!((jobs, snapshot.vacant_household_slots), (20, 0));
    // Families of one or two workers: between half a home a job and one.
    assert!((10.0..=20.0).contains(&need), "{need} homes for {jobs} jobs");
    assert!(offers <= 80 && bound_hits == 0, "{offers} offers, {bound_hits} bound hits");
    // The need and the reserve of a tenth of the twelve families: more than the bar's ten homes.
    assert_eq!(homes.housing_needed_slots, need as u32 + 2);
    assert_eq!(demand.growth_display()[0].bar, 1.0);

    // No site: nothing is built or promised to an employer for the need.
    let plan = &demand.building_actions;
    for zone in [&plan.residential, &plan.commercial, &plan.industrial] {
        assert!(zone.spawns.is_empty() && zone.upgrades.is_empty() && zone.despawns.is_empty());
    }
    assert!(demand.optional_homes.is_empty() && demand.queued_construction.is_empty());

    // Without an outside road nobody comes.
    let mut graph = graph_with_connected_border();
    graph.set_node_type(0, NodeType::Junction);
    let (cut_off, _) = plan_hour(&allocator, &households, &graph);
    assert_eq!(cut_off.last_admission_diagnostics.incoming_household_need, 0.0);
}

// The need as it was before `UI-21`, of a city with a vacancy or a candidate.
fn need_before(
    snapshot: &DailyDemandSnapshot,
    allocator: &BuildingAllocator,
    budget: &HouseholdAdmissionBudget,
    policy: &CityFiscalPolicy,
    seed: usize,
    candidates: &[DemandSpawnCandidate],
) -> u32 {
    let home = |cursor: usize| {
        if allocator.arrival_vacancy(seed).is_some() {
            let (position, home) = allocator.arrival_vacancy(cursor)?;
            let flat_size_m2 = allocator.flat_size_m2(home);
            let level = allocator.buildings[home].level;
            return Some((position, (allocator.applicant_seed(home), flat_size_m2, level)));
        }
        let position = cursor.checked_rem(candidates.len())?;
        let action = &candidates[position].action;
        let flat_size_m2 = allocator.registry.flat_size_m2(&action.asset_id);
        Some((position, (action.parcel_id.raw() as usize, flat_size_m2, 1)))
    };
    (budget.households_to_staff(policy, seed, home))
        .max(u32::from(snapshot.total_household_count == 0))
}

#[test]
fn the_need_changes_only_without_a_vacancy_and_a_candidate() {
    let catalog = load_runtime_economy_catalog().unwrap();
    let config = load_builtin_demand_config().unwrap();
    let policy = CityFiscalPolicy::default();
    let (full, _) = full_town(3, 0);
    let mut vacant = full_town(3, 0).0;
    vacant.buildings[1].occupancy = 2;
    vacant.rebuild_zone_index();
    let home = full.buildings[0].asset_id.clone();
    let graph = graph_with_connected_border();
    let (profiles, book) = parcel_run_both_sides(&graph, ZoneType::Residential);
    let sites: Vec<_> = (free_land(&book, ZoneType::Residential).into_iter())
        .map(|parcel_id| DemandSpawnCandidate {
            action: DemandSpawnAction { parcel_id, asset_id: home.clone() },
        })
        .collect();
    let assets = full.collect_spawn_asset_candidates_by_profile(&profiles, &catalog);
    let mut snapshot = vacant_admission_snapshot();
    for jobs in [0, 1, 7, 60] {
        // Homes over the seeds: the three cases of the old rule, then the full city's.
        let mut total = [0_u32; 4];
        snapshot.move_in_job_slots = jobs;
        let budget = HouseholdAdmissionBudget::from_snapshot(&snapshot, &config);
        for seed in 0..500 {
            for (case, (allocator, candidates)) in
                [(&vacant, &sites[..]), (&vacant, &[]), (&full, &sites[..])].into_iter().enumerate()
            {
                let need = incoming_household_need(
                    &snapshot, allocator, &budget, &policy, seed, candidates, &assets,
                );
                let before =
                    need_before(&snapshot, allocator, &budget, &policy, seed, candidates);
                assert_eq!(need, before, "case {case}, {jobs} jobs, seed {seed}");
                total[case] += need;
            }
            // Neither: the same hour gives the same need, and no home asset gives none.
            let need = |assets| {
                incoming_household_need(&snapshot, &full, &budget, &policy, seed, &[], assets)
            };
            assert_eq!(need(&assets), need(&assets));
            total[3] += need(&assets);
            assert_eq!(need(&Default::default()), 0);
        }
        eprintln!("HOMES_NEEDED {jobs} jobs over 500 hours: {total:?}");
        // The same jobs ask a full city for as many homes as one with room, within a tenth.
        assert_eq!(total.map(|need| need > 0), [jobs > 0; 4]);
        assert!(total[3].abs_diff(total[0]) * 10 <= total[0], "{jobs} jobs: {total:?}");
    }
}
