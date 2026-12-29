// SPDX-License-Identifier: GPL-3.0-or-later

//! What the growth bars say the city lacks (`UI-21`): homes, also with no room left, where the
//! open jobs still ask for families and nothing is built for them; shops; and jobs.

use super::super::admission::HouseholdAdmissionBudget;
use super::super::spawn_need::{StoreSizes, incoming_household_need};
use super::super::workforce::WorkforceReservations;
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

// Plans one hour of the town, with its jobs and homes as they stand, on unzoned land.
fn plan_hour(
    allocator: &BuildingAllocator,
    households: &HouseholdSystem,
    graph: &RegionGraph,
) -> (DemandSystem, DailyDemandSnapshot) {
    plan_hour_on(allocator, households, graph, None, DemandSystem::new())
}

// The hour planned by `demand`, which may hold a queue, on the zoned land of `parcels`.
fn plan_hour_on(
    allocator: &BuildingAllocator,
    households: &HouseholdSystem,
    graph: &RegionGraph,
    parcels: Option<&ParcelBook>,
    mut demand: DemandSystem,
) -> (DemandSystem, DailyDemandSnapshot) {
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    let config = load_builtin_demand_config().unwrap();
    let mut snapshot =
        DailyDemandSnapshot::from_runtime(allocator, households, graph, &config, 100_000.0);
    snapshot.reserve_queued_construction(&catalog, &demand.queued_construction);
    let mut surface = RoadbedSystem::new(512.0);
    surface.compile_dirty(graph);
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
            parcels,
        },
        |_: LandId, _: &str| Some(tuning.logistics.dispatch_fee_currency),
    );
    (demand, snapshot)
}

// Each bar's figure, as the city panel shows it, and the bar.
fn bars(demand: &DemandSystem) -> [(u64, f32); 3] {
    demand.growth_display().map(|entry| {
        let figure = (entry.figures.iter())
            .find(|(key, _)| ["housing_needed", "shops_needed", "jobs_needed"].contains(key));
        (figure.unwrap().1, entry.bar)
    })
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
    assert_eq!((homes.sites.free_lots, homes.spawn_candidates, homes.stock), (0, 0, 12));
    assert_eq!((jobs, snapshot.vacant_household_slots), (20, 0));
    // Families of one or two workers: between half a home a job and one.
    assert!((10.0..=20.0).contains(&need), "{need} homes for {jobs} jobs");
    assert!(offers <= 80 && bound_hits == 0, "{offers} offers, {bound_hits} bound hits");
    // The planner's need has the reserve of a tenth of the twelve families, the bar's has not.
    // Nobody is without a job, so no industry is lacking.
    assert_eq!(homes.housing_needed_slots, need as u32 + 2);
    assert_eq!(bars(&demand), [(need as u64, 1.0), (0, 0.0), (0, 0.0)]);
    // The same with a parcel system in which no land is zoned.
    let graph = graph_with_connected_border();
    let unzoned = parcel_book(&graph);
    let (unzoned, _) =
        plan_hour_on(&allocator, &households, &graph, Some(&unzoned), DemandSystem::new());
    assert_eq!(bars(&unzoned), bars(&demand));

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

#[test]
fn a_full_city_without_an_open_job_lacks_no_home() {
    let (allocator, households) = full_town(2, 0);
    let (demand, _) = plan_hour(&allocator, &households, &graph_with_connected_border());
    let homes = demand.last_building_action_diagnostics.residential;
    assert_eq!(homes.housing_needed_slots, 2, "the planner keeps its reserve");
    assert_eq!(bars(&demand), [(0, 0.0); 3]);
}

#[test]
fn jobless_adults_without_an_open_job_lack_industry_and_no_homes() {
    let graph = graph_with_connected_border();
    let (mut allocator, mut households) = full_town(2, 0);
    for couple in &mut households.households {
        couple.employed_adults = 0;
    }
    let lacking = |allocator: &BuildingAllocator, demand| {
        let (demand, snapshot) = plan_hour_on(allocator, &households, &graph, None, demand);
        assert_eq!(snapshot.open_job_slots, 0);
        let [homes, shops, jobs] = bars(&demand);
        assert_eq!((homes, shops), ((0, 0.0), (0, 0.0)));
        jobs
    };
    assert_eq!(lacking(&allocator, DemandSystem::new()), (24, 1.0));

    // The crews of a workplace in the queue, then of one in building, are taken off.
    let factory = register_test_asset(&mut allocator, "factory", ZoneType::Industrial);
    let crew = u64::from(
        (load_runtime_economy_catalog().unwrap().profile_for_id("food_processor_basic").unwrap())
            .worker_capacity,
    );
    assert!((1..24).contains(&crew));
    let left = 24 - crew;
    let less = (left, (left as f32 / 10.0).min(1.0));
    let (_, book) = parcel_run(&graph, ZoneType::Industrial);
    let action = DemandSpawnAction {
        parcel_id: free_land(&book, ZoneType::Industrial)[0],
        asset_id: factory.clone(),
    };
    let mut queued = DemandSystem::new();
    set_queued_on(&mut queued, &allocator, &book, 0, [(1, ZoneType::Industrial, &action)]);
    assert_eq!(lacking(&allocator, queued), less);
    let mut site = building(ZoneType::Industrial, 0.0, 0, 0, factory);
    site.set_construction_hours_left(5);
    allocator.buildings.push(site);
    allocator.rebuild_zone_index();
    assert_eq!(lacking(&allocator, DemandSystem::new()), less);
}

#[test]
fn an_adult_is_served_only_by_a_job_it_may_hold() {
    let calendar = WorkforceReservations::default();
    let mut snapshot = vacant_admission_snapshot();
    snapshot.existing_unemployed_member_count = 5;
    // Secondary and higher adults among the five, open jobs, those by level, adults left.
    for (schooled, open, open_schooled, left) in [
        ([0, 0], 0, [0, 0], 5),
        ([0, 0], 3, [0, 0], 2),
        ([0, 0], 3, [0, 3], 5),
        ([0, 0], 3, [3, 0], 5),
        ([1, 1], 3, [0, 3], 4),
        ([1, 1], 3, [3, 0], 3),
        ([1, 1], 3, [0, 0], 2),
        ([0, 0], 9, [0, 0], 0),
    ] {
        snapshot.existing_unemployed_schooled = schooled;
        (snapshot.open_job_slots, snapshot.open_jobs_schooled) = (open, open_schooled);
        assert_eq!(calendar.jobs_lacking(&snapshot), left, "{schooled:?} {open} {open_schooled:?}");
    }
}

#[test]
fn households_without_a_store_lack_shops_until_one_is_queued() {
    let graph = graph_with_connected_border();
    let (mut allocator, mut households) = full_town(20, 0);
    let grocery = register_test_asset(&mut allocator, "grocery", ZoneType::Commercial);
    let pharmacy = register_family_asset_with_economy_profile(
        &mut allocator,
        "pharmacy",
        ZoneType::Commercial,
        None,
        1,
        Some("health_essentials_small"),
    );
    let catalog = load_runtime_economy_catalog().unwrap();
    let supplies = catalog.resource_runtime_id_for_id("household_supplies").unwrap();
    let health_shop = catalog.profile_for_id("health_essentials_small").unwrap();
    let health = health_shop.outputs[0].resource_runtime_id;
    let lack = |demand: &DemandSystem| demand.last_building_action_diagnostics.commercial.lack;
    let (demand, snapshot) = plan_hour(&allocator, &households, &graph);
    // What the 240 residents eat, of a grocery's 200 a day, without the refill of their pantries,
    // and the missing first pharmacy's share, under half of one.
    assert_eq!(snapshot.output_absorption.unmet_units(supplies), 240.0);
    let first = snapshot.output_absorption.unmet_units(health) / 120.0;
    assert!((0.3..0.35).contains(&first), "{first}");
    assert_eq!(lack(&demand), 240.0 / 200.0 + first);
    assert_eq!(bars(&demand), [(0, 0.0), (2, 1.0), (0, 0.0)]);

    let (_, book) = parcel_run(&graph, ZoneType::Commercial);
    let action = DemandSpawnAction {
        parcel_id: free_land(&book, ZoneType::Commercial)[0],
        asset_id: grocery.clone(),
    };
    let mut queued = DemandSystem::new();
    set_queued_on(&mut queued, &allocator, &book, 0, [(1, ZoneType::Commercial, &action)]);
    let (queued, snapshot) = plan_hour_on(&allocator, &households, &graph, None, queued);
    // The queue is taken off; the 40 left fill no second grocery.
    assert_eq!(snapshot.output_absorption.unmet_units(supplies), 40.0);
    assert_eq!(bars(&queued)[1], (1, first));

    // Shops scale the bar once they are open; a site does not.
    let shop = building(ZoneType::Commercial, 0.0, 0, 0, grocery);
    let mut site = shop.clone();
    site.set_construction_hours_left(5);
    allocator.buildings.extend([shop, site]);
    allocator.rebuild_zone_index();
    let (demand, _) = plan_hour(&allocator, &households, &graph);
    let shops = demand.last_building_action_diagnostics.commercial;
    assert_eq!((shops.stock, shops.lack), (1, first));

    // A site is a pharmacy of the good already.
    let mut site = building(ZoneType::Commercial, 0.0, 0, 0, pharmacy);
    site.economy_profile_runtime_id = health_shop.runtime_id;
    site.set_construction_hours_left(5);
    allocator.buildings.push(site);
    allocator.rebuild_zone_index();
    assert_eq!(bars(&plan_hour(&allocator, &households, &graph).0)[1], (0, 0.0));

    // Residents who cannot pay need no shop.
    allocator.buildings.truncate(20);
    allocator.rebuild_zone_index();
    for couple in &mut households.households {
        (couple.budget, couple.employed_adults) = (0.0, 0);
        couple.unemployment_days_elapsed = u32::MAX;
    }
    let (demand, snapshot) = plan_hour(&allocator, &households, &graph);
    let field = &snapshot.committed_unmet_commercial_consumer_demand_by_resource;
    assert!(field.iter().any(|&(good, units)| good == supplies && units >= 240.0));
    assert_eq!(bars(&demand)[1], (0, 0.0));
}

#[test]
fn a_lack_of_goods_is_counted_in_the_store_that_would_open() {
    let catalog = load_runtime_economy_catalog().unwrap();
    let [grocery, kiosk, pharmacy] = ["grocery_basic", "grocery_kiosk", "health_essentials_small"]
        .map(|id| catalog.profile_for_id(id).unwrap());
    let [supplies, health] =
        [grocery, pharmacy].map(|profile| profile.outputs[0].resource_runtime_id);
    let goods = [supplies, health];
    // The daily capacity of the stores of each good, and the demand for it.
    let market = |placed: [f32; 2], demand: [f32; 2]| {
        let amounts = |units: [f32; 2]| [(supplies, units[0]), (health, units[1])];
        OutputAbsorptionContext::from_resource_amounts(
            catalog.resource_count(),
            &amounts(placed),
            &amounts(demand),
            1,
            &[],
        )
    };
    let mut sizes = StoreSizes::default();
    let unsold = market([0.0; 2], [500.0, 0.0]);
    assert_eq!(sizes.shops_lacking(goods.into_iter(), &unsold), 0.0, "no asset sells it");
    for profile in [kiosk, pharmacy, grocery] {
        sizes.add(profile);
    }
    // Groceries sell 200 a day, kiosks 25, pharmacies 120.
    for (placed, demand, shops) in [
        ([0.0, 0.0], [0.0, 0.0], 0.0),
        ([0.0, 0.0], [50.0, 0.0], 2.0),
        ([0.0, 0.0], [100.0, 0.0], 0.5),
        ([0.0, 0.0], [500.0, 0.0], 2.5),
        ([0.0, 0.0], [300.0, 60.0], 2.0),
        // Below half a store: its share of the good's first store, nothing beside another.
        ([0.0, 0.0], [5.0, 0.0], 0.2),
        ([200.0, 0.0], [205.0, 0.0], 0.0),
        ([0.0, 0.0], [0.0, 30.0], 0.25),
        ([0.0, 120.0], [0.0, 150.0], 0.0),
        ([0.0, 120.0], [0.0, 180.0], 0.5),
    ] {
        let lacking = sizes.shops_lacking(goods.into_iter(), &market(placed, demand));
        assert_eq!(lacking, shops, "{placed:?} {demand:?}");
    }
    // The one missed most, of those it could fill (`UI-25`).
    for (placed, demand, wanted) in [
        ([0.0, 0.0], [5.0, 30.0], None),
        ([0.0, 0.0], [50.0, 30.0], Some((supplies, 25.0))),
        ([0.0, 0.0], [120.0, 120.0], Some((health, 120.0))),
        ([0.0, 120.0], [500.0, 180.0], Some((supplies, 200.0))),
    ] {
        let shop = sizes.wanted_shop(goods.into_iter(), &market(placed, demand));
        assert_eq!(shop.map(|shop| (shop.good, shop.units)), wanted, "{placed:?} {demand:?}");
    }
    // Four kiosks' customers fill a grocery with what is left over.
    sizes.commit(kiosk.runtime_id, 4.0);
    let kiosks = market([100.0, 0.0], [110.0, 0.0]);
    assert_eq!(sizes.shops_lacking(goods.into_iter(), &kiosks), 0.05);
}

#[test]
fn an_empty_town_lacks_its_first_home_only() {
    let mut allocator = BuildingAllocator::new();
    for (name, zone) in [
        ("home", ZoneType::Residential),
        ("shop", ZoneType::Commercial),
        ("factory", ZoneType::Industrial),
    ] {
        register_test_asset(&mut allocator, name, zone);
    }
    allocator.rebuild_zone_index();
    let (demand, _) =
        plan_hour(&allocator, &HouseholdSystem::new(), &graph_with_connected_border());
    assert_eq!(bars(&demand), [(1, 0.1), (0, 0.0), (0, 0.0)]);
}

#[test]
fn the_bars_figures_change_no_plan() {
    let graph = graph_with_connected_border();
    let (mut allocator, mut households) = full_town(20, 0);
    register_test_asset(&mut allocator, "grocery", ZoneType::Commercial);
    for couple in households.households.iter_mut().take(60) {
        couple.employed_adults = 0;
    }
    for couple in &mut households.households {
        couple.gross_daily_wages = 1_000.0;
    }
    for zone in [ZoneType::Residential, ZoneType::Commercial, ZoneType::Industrial] {
        let (_, book) = parcel_run_both_sides(&graph, zone);
        let plan = |demand| plan_hour_on(&allocator, &households, &graph, Some(&book), demand).0;
        let plain = plan(DemandSystem::new());
        // The last hour's figures, far off, and a reader of them leave the hour's plan as it is.
        let mut shown = DemandSystem::new();
        let records = &mut shown.last_building_action_diagnostics;
        for record in [&mut records.residential, &mut records.commercial, &mut records.industrial] {
            (record.assessed, record.lack, record.stock) = (true, 1.0e6, 7);
        }
        shown.growth_display();
        let shown = plan(shown);
        assert_eq!(format!("{:?}", shown.building_actions), format!("{:?}", plain.building_actions));
        assert_eq!(format!("{:?}", shown.optional_homes), format!("{:?}", plain.optional_homes));
        assert_eq!(shown.growth_display_key(), plain.growth_display_key());
        if zone != ZoneType::Industrial {
            let plan = &plain.building_actions;
            assert!(plan.residential.spawns.len() + plan.commercial.spawns.len() > 0, "{zone:?}");
        }
    }
}
