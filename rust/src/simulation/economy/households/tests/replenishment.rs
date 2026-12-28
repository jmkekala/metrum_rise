// SPDX-License-Identifier: GPL-3.0-or-later

//! Household shopping, reservation, shortage, and cancellation tests.

use super::support::*;
use super::*;
use crate::simulation::core::handles::Handle;
use crate::simulation::economy::agents::{
    ACTIVITY_HOME, ACTIVITY_SHOPPING, ACTIVITY_WORK, AgentHandle,
};

#[test]
fn each_household_runs_one_hour_per_hour_at_its_own_phase() {
    use crate::simulation::core::phases::PHASES_PER_HOUR;

    let mut households = HouseholdSystem::new();
    let mut agents = AgentSystem::new();
    for household_id in 0..64 {
        households
            .households
            .push(make_household(usize::MAX, 2, 5.0, 3.0));
        // The phase recounts the members before they consume.
        for _ in 0..2 {
            let member = agents.spawn_housed_agent(usize::MAX, 0.0, 0.0);
            agents.assign_household_id(member, household_id);
        }
    }
    households
        .handles
        .register_appended(households.households.len());
    let mut allocator = BuildingAllocator::new();
    let mut runs = vec![0_u32; households.households.len()];
    let mut phase = Vec::new();
    for slot in 0..PHASES_PER_HOUR {
        households.handles.phases().hourly(slot, &mut phase);
        let before: Vec<f32> = households.households.iter().map(|h| h.stock).collect();
        households.run_household_phase(&phase, &mut agents, &mut allocator);
        for (hid, household) in households.households.iter().enumerate() {
            let in_phase = phase.contains(&households.handles.handle(hid));
            assert_eq!(
                household.stock != before[hid],
                in_phase,
                "household {hid} slot {slot}"
            );
            runs[hid] += u32::from(in_phase);
        }
    }
    assert!(runs.iter().all(|&count| count == 1), "{runs:?}");
}

#[test]
fn household_replenishment_uses_one_visible_shopper_trip() {
    let household = Household {
        home_building_id: 0,
        power_arrears: Default::default(),
        budget: 300.0,
        stock: 0.0,
        member_count: 2,
        child_count: 0,
        adult_count: 2,
        employed_adults: 0,
        unemployed_schooled: [0; 2],
        gross_daily_wages: 0.0,
        shopping_has_car: false,
        elder_count: 0,
        consumption_rate: 1.0,
        stock_days: 0.0,
        replenishment_state: REPLENISHMENT_NEEDS,
        cooldown_hours: 0,
        replenishment_failure_count: 0,
        reserved_store_building_id: usize::MAX,
        reserved_amount: 0.0,
        reserved_total_cost: 0.0,
        shopping_agent: crate::simulation::economy::agents::AgentHandle::NONE,
        shopping_timeout_hours_remaining: 0,
        supply_store: usize::MAX,
        stay_failure_days: 0,
        unhoused_days_elapsed: 0,
        replenishment_offset_hours: 0,
        unemployment_days_elapsed: 0,
        food_aid: Default::default(),
    };
    let (mut households, mut allocator, mut agents, network, graph) =
        setup_replenishment_world(household, "replenish_res", "replenish_com", 50.0, 20.0);

    households.run_household_replenishment(&mut agents, &mut allocator, &network, &graph, 0);
    assert_eq!(
        households.households[0].replenishment_state,
        REPLENISHMENT_SHOPPING_TO_STORE
    );
    let shopper = agents
        .resolve_agent(households.households[0].shopping_agent)
        .unwrap_or(usize::MAX);
    let catalog = load_runtime_economy_catalog().expect("runtime economy catalog");
    let household_supplies = catalog
        .resource_runtime_id_for_id("household_supplies")
        .expect("household supplies resource");
    assert_eq!(
        allocator.buildings[1].inventory_units(household_supplies),
        40.0
    );
    assert!((households.households[0].budget - 8.4).abs() < 0.001);
    assert_eq!(agents.planned_target_building[shopper], 1);
    assert_eq!(agents.planned_activity[shopper], 2);

    arrive_agent_at_building(&mut agents, shopper, 1, 2);
    households.run_household_replenishment(&mut agents, &mut allocator, &network, &graph, 0);
    assert_eq!(
        households.households[0].replenishment_state,
        REPLENISHMENT_SHOPPING_RETURNING
    );
    assert_eq!(households.households[0].stock, 0.0);
    assert!((allocator.buildings[1].revenue - 270.0).abs() < 0.001);
    assert_eq!(agents.planned_target_building[shopper], 0);
    assert_eq!(agents.planned_activity[shopper], ACTIVITY_SHOPPING);

    arrive_agent_at_building(&mut agents, shopper, 0, ACTIVITY_SHOPPING);
    // An hourly return reminder may still be queued when the physical arrival completes.
    agents.planned_target_building[shopper] = 0;
    agents.planned_activity[shopper] = ACTIVITY_SHOPPING;
    households.run_household_replenishment(&mut agents, &mut allocator, &network, &graph, 0);
    assert_eq!(
        households.households[0].replenishment_state,
        REPLENISHMENT_FULFILLED
    );
    assert_eq!(households.households[0].stock, 10.0);
    assert_eq!(agents.activity[shopper], ACTIVITY_HOME);
    assert_eq!(agents.planned_target_building[shopper], usize::MAX);
    assert_eq!(agents.planned_activity[shopper], ACTIVITY_HOME);
}

#[test]
fn household_replenishment_reservation_uses_live_policy_vat() {
    let household = Household {
        home_building_id: 0,
        power_arrears: Default::default(),
        budget: 1_000.0,
        stock: 0.0,
        member_count: 2,
        child_count: 0,
        adult_count: 2,
        employed_adults: 0,
        unemployed_schooled: [0; 2],
        gross_daily_wages: 0.0,
        shopping_has_car: false,
        elder_count: 0,
        consumption_rate: 1.0,
        stock_days: 0.0,
        replenishment_state: REPLENISHMENT_NEEDS,
        cooldown_hours: 0,
        replenishment_failure_count: 0,
        reserved_store_building_id: usize::MAX,
        reserved_amount: 0.0,
        reserved_total_cost: 0.0,
        shopping_agent: crate::simulation::economy::agents::AgentHandle::NONE,
        shopping_timeout_hours_remaining: 0,
        supply_store: usize::MAX,
        stay_failure_days: 0,
        unhoused_days_elapsed: 0,
        replenishment_offset_hours: 0,
        unemployment_days_elapsed: 0,
        food_aid: Default::default(),
    };
    let (mut households, mut allocator, mut agents, network, graph) =
        setup_replenishment_world(household, "live_vat_res", "live_vat_store", 50.0, 20.0);

    let live_household_vat_rate = 0.20;
    households.run_household_operational_hour(
        &mut agents,
        &mut allocator,
        &network,
        &graph,
        0,
        live_household_vat_rate,
    );

    let catalog = load_runtime_economy_catalog().expect("runtime economy catalog");
    let unit_price = catalog
        .profile_for_id("grocery_basic")
        .expect("grocery starter profile")
        .unit_price_currency;
    let reserved_amount = households.households[0].reserved_amount;
    let expected_reserved_total = reserved_amount * unit_price * (1.0 + live_household_vat_rate);
    assert!((reserved_amount - 10.0).abs() < 0.001);
    assert!(
        (households.households[0].reserved_total_cost - expected_reserved_total).abs() < 0.001,
        "reserved_total_cost should be priced with live VAT"
    );
}

#[test]
fn child_at_home_does_not_carry_household_shopping_trip() {
    let household = Household {
        home_building_id: 0,
        power_arrears: Default::default(),
        budget: 300.0,
        stock: 0.0,
        member_count: 2,
        child_count: 1,
        adult_count: 1,
        employed_adults: 0,
        unemployed_schooled: [0; 2],
        gross_daily_wages: 0.0,
        shopping_has_car: false,
        elder_count: 0,
        consumption_rate: 1.0,
        stock_days: 0.0,
        replenishment_state: REPLENISHMENT_NEEDS,
        cooldown_hours: 0,
        replenishment_failure_count: 0,
        reserved_store_building_id: usize::MAX,
        reserved_amount: 0.0,
        reserved_total_cost: 0.0,
        shopping_agent: crate::simulation::economy::agents::AgentHandle::NONE,
        shopping_timeout_hours_remaining: 0,
        supply_store: usize::MAX,
        stay_failure_days: 0,
        unhoused_days_elapsed: 0,
        replenishment_offset_hours: 0,
        unemployment_days_elapsed: 0,
        food_aid: Default::default(),
    };
    let (mut households, mut allocator, mut agents, network, graph) =
        setup_replenishment_world(household, "child_shop_res", "child_shop_com", 50.0, 20.0);
    let child = 0;
    agents.age_group[child] = AGE_CHILD;
    let adult = agents.spawn_housed_agent(0, 0.0, 0.0);
    agents.assign_household_id(adult, 0);
    agents.current_building[adult] = 1;
    agents.transit[adult] = TRANSIT_IN_BUILDING;
    agents.activity[adult] = 2;

    households.run_household_replenishment(&mut agents, &mut allocator, &network, &graph, 0);

    assert_eq!(
        households.households[0].replenishment_state,
        REPLENISHMENT_WAITING_FOR_SHOPPER
    );
    assert_eq!(
        households.households[0].shopping_agent,
        crate::simulation::economy::agents::AgentHandle::NONE
    );
    let catalog = load_runtime_economy_catalog().expect("runtime economy catalog");
    let household_supplies = catalog
        .resource_runtime_id_for_id("household_supplies")
        .expect("household supplies resource");
    assert_eq!(
        allocator.buildings[1].inventory_units(household_supplies),
        50.0
    );
}

#[test]
fn elder_can_carry_household_shopping_trip() {
    let household = Household {
        home_building_id: 0,
        power_arrears: Default::default(),
        budget: 300.0,
        stock: 0.0,
        member_count: 1,
        child_count: 0,
        adult_count: 0,
        employed_adults: 0,
        unemployed_schooled: [0; 2],
        gross_daily_wages: 0.0,
        shopping_has_car: false,
        elder_count: 1,
        consumption_rate: 1.0,
        stock_days: 0.0,
        replenishment_state: REPLENISHMENT_NEEDS,
        cooldown_hours: 0,
        replenishment_failure_count: 0,
        reserved_store_building_id: usize::MAX,
        reserved_amount: 0.0,
        reserved_total_cost: 0.0,
        shopping_agent: crate::simulation::economy::agents::AgentHandle::NONE,
        shopping_timeout_hours_remaining: 0,
        supply_store: usize::MAX,
        stay_failure_days: 0,
        unhoused_days_elapsed: 0,
        replenishment_offset_hours: 0,
        unemployment_days_elapsed: 0,
        food_aid: Default::default(),
    };
    let (mut households, mut allocator, mut agents, network, graph) =
        setup_replenishment_world(household, "elder_shop_res", "elder_shop_com", 50.0, 20.0);
    agents.age_group[0] = AGE_ELDER;

    households.run_household_replenishment(&mut agents, &mut allocator, &network, &graph, 0);

    assert_eq!(
        households.households[0].replenishment_state,
        REPLENISHMENT_SHOPPING_TO_STORE
    );
    assert_eq!(
        agents.resolve_agent(households.households[0].shopping_agent),
        Some(0)
    );
}

#[test]
fn zero_stock_household_bypasses_replenishment_stagger_when_store_has_supply() {
    let household = Household {
        home_building_id: 0,
        power_arrears: Default::default(),
        budget: 300.0,
        stock: 0.0,
        member_count: 2,
        child_count: 0,
        adult_count: 2,
        employed_adults: 0,
        unemployed_schooled: [0; 2],
        gross_daily_wages: 0.0,
        shopping_has_car: false,
        elder_count: 0,
        consumption_rate: 1.0,
        stock_days: 0.0,
        replenishment_state: REPLENISHMENT_STABLE,
        cooldown_hours: 0,
        replenishment_failure_count: 0,
        reserved_store_building_id: usize::MAX,
        reserved_amount: 0.0,
        reserved_total_cost: 0.0,
        shopping_agent: crate::simulation::economy::agents::AgentHandle::NONE,
        shopping_timeout_hours_remaining: 0,
        supply_store: usize::MAX,
        stay_failure_days: 0,
        unhoused_days_elapsed: 0,
        replenishment_offset_hours: 5,
        unemployment_days_elapsed: 0,
        food_aid: Default::default(),
    };
    let (mut households, mut allocator, mut agents, network, graph) = setup_replenishment_world(
        household,
        "urgent_replenish_res",
        "urgent_replenish_com",
        50.0,
        20.0,
    );

    households.run_household_replenishment(&mut agents, &mut allocator, &network, &graph, 0);

    assert_eq!(
        households.households[0].replenishment_state,
        REPLENISHMENT_SHOPPING_TO_STORE
    );
}

#[test]
fn household_can_restock_from_far_store() {
    let household = Household {
        home_building_id: 0,
        power_arrears: Default::default(),
        budget: 300.0,
        stock: 0.0,
        member_count: 2,
        child_count: 0,
        adult_count: 2,
        employed_adults: 0,
        unemployed_schooled: [0; 2],
        gross_daily_wages: 0.0,
        shopping_has_car: false,
        elder_count: 0,
        consumption_rate: 1.0,
        stock_days: 0.0,
        replenishment_state: REPLENISHMENT_STABLE,
        cooldown_hours: 0,
        replenishment_failure_count: 0,
        reserved_store_building_id: usize::MAX,
        reserved_amount: 0.0,
        reserved_total_cost: 0.0,
        shopping_agent: crate::simulation::economy::agents::AgentHandle::NONE,
        shopping_timeout_hours_remaining: 0,
        supply_store: usize::MAX,
        stay_failure_days: 0,
        unhoused_days_elapsed: 0,
        replenishment_offset_hours: 5,
        unemployment_days_elapsed: 0,
        food_aid: Default::default(),
    };
    let (mut households, mut allocator, mut agents, network, graph) =
        setup_replenishment_world(household, "far_store_res", "far_store_com", 50.0, 6_000.0);

    households.run_household_replenishment(&mut agents, &mut allocator, &network, &graph, 0);

    assert_eq!(
        households.households[0].replenishment_state,
        REPLENISHMENT_SHOPPING_TO_STORE
    );
    assert_eq!(households.households[0].reserved_store_building_id, 1);
}

// A home at x = 0 and 409 stores along the street: 24 within 250 m, the 25th (building 25) alone
// at 1 km and the rest beyond 2 km. The household's census claimer is `claimer`, which holds
// `claimer_stock` supplies; every other store holds 50.
fn claimer_town(
    claimer: usize,
    claimer_stock: f32,
) -> (
    HouseholdSystem,
    BuildingAllocator,
    AgentSystem,
    RegionGraph,
    TransitNetwork,
) {
    let mut households = HouseholdSystem::new();
    let mut household = make_household(0, 2, 300.0, 0.0);
    household.replenishment_state = REPLENISHMENT_NEEDS;
    household.supply_store = claimer;
    households.households.push(household);

    let (graph, network) = work_graph_to(6_300.0);
    let mut allocator = BuildingAllocator::new();
    let residential_asset =
        register_test_asset(&mut allocator, "test", "claimer_res", ZoneClass::Residential);
    let commercial_asset =
        register_test_asset(&mut allocator, "test", "claimer_com", ZoneClass::Commercial);
    allocator.buildings.push(make_building(
        0.0,
        ZoneType::Residential,
        &residential_asset,
        0.0,
    ));
    for i in 0..409 {
        let x = if i == 24 {
            1_000.0
        } else if i < 24 {
            20.0 + i as f32 * 10.0
        } else {
            2_000.0 + i as f32 * 10.0
        };
        let stock = if i + 1 == claimer { claimer_stock } else { 50.0 };
        allocator.buildings.push(make_building(
            x,
            ZoneType::Commercial,
            &commercial_asset,
            stock,
        ));
    }
    allocator.rebuild_zone_index();
    allocator.rebuild_entrance_cache(&graph, &network.lane_system);

    let mut agents = AgentSystem::new();
    let shopper = agents.spawn_housed_agent(0, 0.0, 0.0);
    agents.assign_household_id(shopper, 0);
    agents.current_building[shopper] = 0;
    agents.transit[shopper] = TRANSIT_IN_BUILDING;
    agents.activity[shopper] = 0;
    (households, allocator, agents, graph, network)
}

// `ECON-22` bar 5: every restock whose census claimer is stocked and reachable buys there, near
// or far, whatever stores stand nearer.
#[test]
fn restock_buys_at_a_stocked_reachable_claimer() {
    for claimer in [1, 13, 24, 25, 26, 200, 409] {
        let (mut households, mut allocator, mut agents, graph, network) =
            claimer_town(claimer, 50.0);
        households.run_household_replenishment(&mut agents, &mut allocator, &network, &graph, 0);
        let household = &households.households[0];
        assert_eq!(
            household.replenishment_state, REPLENISHMENT_SHOPPING_TO_STORE,
            "claimer {claimer}"
        );
        assert_eq!(
            household.reserved_store_building_id, claimer,
            "claimer {claimer}"
        );
    }
}

// A claimer sold out, or none, leaves the search for the quickest store (`ECON-22` part S).
#[test]
fn restock_without_a_stocked_claimer_searches_quickest_first() {
    for claimer in [25, usize::MAX] {
        let (mut households, mut allocator, mut agents, graph, network) =
            claimer_town(claimer, 0.0);
        households.run_household_replenishment(&mut agents, &mut allocator, &network, &graph, 0);
        let household = &households.households[0];
        assert_eq!(
            household.replenishment_state,
            REPLENISHMENT_SHOPPING_TO_STORE
        );
        assert_eq!(household.reserved_store_building_id, 1, "claimer {claimer}");
    }
}

// A T of three roads at different speeds: the street along x from -100 m to 4,500 m, 50 m/s
// west of the junction at x = 1,500 m and 20 m/s east of it, and a 12 m/s branch north from the
// junction to z = 3,500 m. Homes on every road, stores in several 512 m rings around each,
// one pair at one spot (a tie) and three sold out. Returns the town and its homes.
fn quickest_store_town() -> (
    HouseholdSystem,
    BuildingAllocator,
    RegionGraph,
    TransitNetwork,
    Vec<usize>,
) {
    let mut graph = RegionGraph::new();
    let west = graph.add_node(Vector3::new(-100.0, 0.0, 0.0), NodeType::Junction);
    let junction = graph.add_node(Vector3::new(1_500.0, 0.0, 0.0), NodeType::Junction);
    let east = graph.add_node(Vector3::new(4_500.0, 0.0, 0.0), NodeType::Junction);
    let north = graph.add_node(Vector3::new(1_500.0, 0.0, 3_500.0), NodeType::Junction);
    graph.add_edge(make_road_edge(west, junction, -100.0, 1_500.0));
    let mut edge = make_road_edge(junction, east, 1_500.0, 4_500.0);
    edge.speed_limit = 20.0;
    graph.add_edge(edge);
    let mut edge = make_road_edge(junction, north, 0.0, 3_500.0);
    edge.speed_limit = 12.0;
    edge.geometry = vec![Vector3::new(1_500.0, 0.0, 0.0), Vector3::new(1_500.0, 0.0, 3_500.0)];
    edge.physical_geometry = edge.geometry.clone();
    graph.add_edge(edge);
    graph.rebuild_adjacency_list();
    let mut network = TransitNetwork::new();
    network.lane_system.rebuild(&mut graph);
    network.cch_graph = CchGraph::build(&graph);

    let mut allocator = BuildingAllocator::new();
    let residential =
        register_test_asset(&mut allocator, "test", "quickest_res", ZoneClass::Residential);
    let commercial =
        register_test_asset(&mut allocator, "test", "quickest_com", ZoneClass::Commercial);
    // (edge, position along it, zone, stock)
    let mut sites = Vec::new();
    for (edge, x) in [(0, 0.0), (0, 1_400.0), (1, 2_800.0), (1, 4_300.0)] {
        sites.push((edge, x, ZoneType::Residential, 0.0));
    }
    for z in [800.0, 3_200.0] {
        sites.push((2, z, ZoneType::Residential, 0.0));
    }
    for (x, stock) in [(-50.0, 50.0), (300.0, 50.0), (700.0, 0.0), (1_450.0, 50.0)] {
        sites.push((0, x, ZoneType::Commercial, stock));
    }
    for (x, stock) in [
        (1_600.0, 50.0),
        (2_100.0, 50.0),
        (2_100.0, 50.0),
        (2_600.0, 0.0),
        (3_100.0, 50.0),
        (3_600.0, 50.0),
        (4_100.0, 50.0),
        (4_400.0, 50.0),
    ] {
        sites.push((1, x, ZoneType::Commercial, stock));
    }
    for (z, stock) in [
        (200.0, 50.0),
        (600.0, 50.0),
        (1_100.0, 0.0),
        (1_700.0, 50.0),
        (2_400.0, 50.0),
        (3_000.0, 50.0),
        (3_400.0, 50.0),
    ] {
        sites.push((2, z, ZoneType::Commercial, stock));
    }
    let mut homes = Vec::new();
    for (edge, along, zone, stock) in sites {
        let asset = if zone == ZoneType::Residential { &residential } else { &commercial };
        let mut building = make_building(along, zone, asset, stock);
        building.edge_idx = edge;
        if edge == 2 {
            building.center_x = 1_500.0;
            building.center_y = along;
            building.facing_dir = Vector2::new(1.0, 0.0);
        }
        if zone == ZoneType::Residential {
            homes.push(allocator.buildings.len());
        }
        allocator.buildings.push(building);
    }
    allocator.rebuild_zone_index();
    allocator.rebuild_entrance_cache(&graph, &network.lane_system);
    (HouseholdSystem::new(), allocator, graph, network, homes)
}

// `ECON-22` part S step 2, in both modes: the stores the ring scan keeps equal a ranking of every
// stocked store by the same trip estimate, ties to the lower building index, among those whose
// round trip is feasible; and the straight-line bound spares estimates.
#[test]
fn quickest_store_scan_matches_a_ranking_of_every_stocked_store() {
    use super::super::destinations::store_sells_supplies;
    use super::super::replenishment::shopping_route_is_feasible;
    use crate::simulation::economy::agents::tick::estimate_building_origin_trip_seconds;
    let (mut households, mut allocator, graph, network, homes) = quickest_store_town();
    let catalog = load_runtime_economy_catalog().expect("runtime economy catalog");
    let supplies = household_supply_resource_runtime_id(&catalog);
    let count = std::sync::atomic::AtomicU32::new(0);
    let stocked: Vec<usize> = (0..allocator.buildings.len())
        .filter(|&idx| store_sells_supplies(&catalog, &allocator.buildings[idx], supplies))
        .collect();
    assert_eq!(stocked.len(), 16);
    let (mut estimates, mut far_kept, mut branch_kept) = (0, 0, 0);
    for &home in &homes {
        for has_car in [false, true] {
            let mut ranked: Vec<(u16, usize)> = stocked
                .iter()
                .filter_map(|&store| {
                    let seconds = estimate_building_origin_trip_seconds(
                        home, store, has_car, &allocator, &network, &graph, &count, None,
                    )?;
                    shopping_route_is_feasible(
                        home, store, has_car, &allocator, &network, &graph, &count,
                    )
                    .then_some((seconds, store))
                })
                .collect();
            ranked.sort_unstable();
            let oracle: Vec<usize> = ranked.iter().take(4).map(|&(_, store)| store).collect();
            let (kept, used) =
                households.quickest_stores_for_test(home, home, has_car, &mut allocator, &network, &graph, None);
            assert_eq!(kept, oracle, "home {home} car {has_car}: ranked {ranked:?}");
            estimates += used;
            let centre = |idx: usize| {
                let building = &allocator.buildings[idx];
                (building.center_x, building.center_y)
            };
            let (hx, hy) = centre(home);
            far_kept += kept
                .iter()
                .filter(|&&store| {
                    let (x, y) = centre(store);
                    (x - hx).hypot(y - hy) > 1_024.0
                })
                .count();
            branch_kept += kept
                .iter()
                .filter(|&&store| allocator.buildings[store].edge_idx == 2)
                .count();
        }
    }
    // The scene reaches past two rings and onto the branch, and the bound spares estimates.
    assert!(far_kept > 0 && branch_kept > 0, "far {far_kept} branch {branch_kept}");
    let all = (homes.len() * 2 * stocked.len()) as u32;
    assert!(estimates < all, "{estimates} estimates of {all}");
}

// `ECON-38`: the same ranking from a workplace, by the summed estimate of work to store and store
// to home, from every building of the town for every home, in both modes: the two-term bound and
// ring stop lose no store and spare estimates.
#[test]
fn quickest_store_scan_from_a_workplace_matches_a_ranking_by_the_way_home() {
    use crate::simulation::economy::agents::tick::estimate_building_origin_trip_seconds;
    let (mut households, mut allocator, graph, network, homes) = quickest_store_town();
    let count = std::sync::atomic::AtomicU32::new(0);
    let stocked = stocked_stores(&allocator);
    let (mut estimates, mut searches, mut moved) = (0, 0, 0);
    for &home in &homes {
        for work in (0..allocator.buildings.len()).filter(|&work| work != home) {
            for has_car in [false, true] {
                let leg = |from, to| {
                    estimate_building_origin_trip_seconds(
                        from, to, has_car, &allocator, &network, &graph, &count, None,
                    )
                };
                let oracle = four_quickest(&stocked, |store| {
                    Some(leg(work, store)?.saturating_add(leg(store, home)?))
                });
                let (kept, used) = households.quickest_stores_for_test(
                    work, home, has_car, &mut allocator, &network, &graph, None,
                );
                assert_eq!(kept, oracle, "work {work} home {home} car {has_car}");
                estimates += used;
                searches += 1;
                let (from_home, _) = households.quickest_stores_for_test(
                    home, home, has_car, &mut allocator, &network, &graph, None,
                );
                moved += u32::from(from_home != kept);
            }
        }
    }
    let all = searches * stocked.len() as u32;
    assert!(estimates < all, "{estimates} estimates of {all}");
    assert!(moved > searches / 4, "{moved} of {searches} searches differ from the home's");
}

// The ranking of the test above with the city's parking: the worker's car stands at its
// workplace, at home, or is out with another member.
#[test]
fn quickest_store_scan_from_a_workplace_ranks_by_the_cars_actual_bays() {
    use crate::simulation::economy::agents::tick::ResidentMobility;
    let (_, mut allocator, graph, network, homes) = quickest_store_town();
    let stocked = stocked_stores(&allocator);
    let (agents, mut parking, car) = one_car_town(&mut allocator, &network, &graph, homes[0]);
    let (mut driven, mut walked) = (0, 0);
    for &home in &homes {
        for work in [7, 9, 13, 17, 23].map(|site| site.min(allocator.buildings.len() - 1)) {
            for (bay, away) in [(work, false), (home, false), (work, true)] {
                stand_car(&mut parking, car, &allocator, bay);
                let mut mobility = ResidentMobility::for_agent(&parking, &agents, 0);
                assert!(mobility.eligible);
                mobility.eligible = !away;
                let oracle = four_quickest(&stocked, |store| {
                    mobility.chain_seconds(
                        work, store, home, &allocator, &network, &graph, &agents.pathfind_count,
                    )
                });
                assert_eq!(oracle.len(), 4);
                // A new system each time: the destination index is the hour's, not the car's.
                let (kept, _) = HouseholdSystem::new().quickest_stores_for_test(
                    work, home, !away, &mut allocator, &network, &graph, Some(mobility),
                );
                assert_eq!(kept, oracle, "work {work} home {home} car at {bay}, away {away}");
                if away { walked += 1 } else { driven += 1 }
            }
        }
    }
    assert_eq!((driven, walked), (homes.len() * 10, homes.len() * 5));
}

fn stocked_stores(allocator: &BuildingAllocator) -> Vec<usize> {
    let catalog = load_runtime_economy_catalog().expect("runtime economy catalog");
    let supplies = household_supply_resource_runtime_id(&catalog);
    (0..allocator.buildings.len())
        .filter(|&idx| {
            super::super::destinations::store_sells_supplies(
                &catalog, &allocator.buildings[idx], supplies,
            )
        })
        .collect()
}

// The four stores of the least `seconds`, ties to the lower building index.
fn four_quickest(stores: &[usize], seconds: impl Fn(usize) -> Option<u16>) -> Vec<usize> {
    let mut ranked: Vec<(u16, usize)> = stores
        .iter()
        .filter_map(|&store| Some((seconds(store)?, store)))
        .collect();
    ranked.sort_unstable();
    ranked.into_iter().take(4).map(|(_, store)| store).collect()
}

// `parking` with one bay five metres beside every building's door.
fn door_bays(
    allocator: &mut BuildingAllocator,
    network: &TransitNetwork,
    graph: &RegionGraph,
) -> crate::simulation::parking::ParkingSystem {
    use crate::simulation::parking::{Bay, ParkingSystem, PlaceSource};
    allocator.building_handles.register_appended(allocator.buildings.len());
    let mut parking = ParkingSystem::default();
    for b in 0..allocator.buildings.len() {
        let e = &allocator.entrances[b];
        let pos = e.door_pos + Vector2::new(5.0, 0.0);
        parking.add_place(
            PlaceSource::Building { building: allocator.building_handles.handle(b).to_bits(), anchor: 0 },
            Bay {
                identity: [0, b as u64],
                position: [pos.x, 0.0, pos.y],
                path: [[e.curb_pos.x, e.curb_pos.y], [pos.x, e.curb_pos.y], [pos.x, pos.y + 3.0], [pos.x, pos.y]],
                heading: 0.0,
                width: 2.5,
                length: 5.0,
            },
        );
    }
    let all: Vec<usize> = (0..allocator.buildings.len()).collect();
    parking.rebuild_candidates(&all, allocator, network, graph, None);
    parking
}

// Bays at every door, and one adult living in `home` whose household car stands there.
pub(super) fn one_car_town(
    allocator: &mut BuildingAllocator,
    network: &TransitNetwork,
    graph: &RegionGraph,
    home: usize,
) -> (AgentSystem, crate::simulation::parking::ParkingSystem, Handle<crate::simulation::parking::Vehicle>) {
    let mut parking = door_bays(allocator, network, graph);
    let door = allocator.building_handles.handle(home).to_bits();
    let car = parking.assign_household(0, crate::simulation::zoning::profiles::ZoneDensity::Low, [0.0; 2]);
    parking.park_new_car(car, door);
    parking.seed_fixture_car(car, door);
    let mut agents = AgentSystem::new();
    let agent = agents.spawn_housed_agent(home, 0.0, 0.0);
    agents.parking_trip[agent].vehicle = car;
    (agents, parking, car)
}

// Household car `car` standing free in the first bay of `building`.
fn stand_car(
    parking: &mut crate::simulation::parking::ParkingSystem,
    car: Handle<crate::simulation::parking::Vehicle>,
    allocator: &BuildingAllocator,
    building: usize,
) {
    let door = allocator.building_handles.handle(building).to_bits();
    let bay = parking.first_free_candidate_moving(door, car, Handle::NONE).unwrap().place;
    if parking.vehicle_place(car) != Some(bay) {
        assert!(parking.reserve(car, bay));
        parking.release(car);
        assert!(parking.occupy(car, bay));
    }
}

// `ECON-38` oracle: work to store to home with home as the workplace is the round trip the
// restock proves, over a road that can be walked and driven, driven both ways or driven one way,
// with the car at home, at the store, at a third building, out with another member, taken as
// parked at home, or none. The legs are those the car makes: the second leg equals the estimate
// from the store once the car stands in the bay the first leg books.
#[test]
fn a_chain_back_to_its_origin_is_the_round_trip() {
    use crate::simulation::economy::agents::tick::ResidentMobility;
    // [round trip, a walk to the store] over every case.
    let mut seen = [[0; 2]; 2];
    let mut driven_legs = 0;
    for (walkable, both_ways) in [(true, true), (false, true), (false, false)] {
        let mut graph = RegionGraph::new();
        let nodes = [-100.0, 1_000.0, 3_000.0, 4_000.0]
            .map(|x| graph.add_node(Vector3::new(x, 0.0, 0.0), NodeType::Junction));
        graph.add_edge(make_road_edge(nodes[0], nodes[1], -100.0, 1_000.0));
        let mut middle = make_road_edge(nodes[1], nodes[2], 1_000.0, 3_000.0);
        if !walkable {
            middle.allowed_types = TransitFlags::CAR;
            middle.sidewalks = crate::simulation::network::graph::SidewalkSides::NONE;
        }
        middle.bkw_lanes = u8::from(both_ways);
        graph.add_edge(middle);
        graph.add_edge(make_road_edge(nodes[2], nodes[3], 3_000.0, 4_000.0));
        graph.rebuild_adjacency_list();
        let mut network = TransitNetwork::new();
        network.lane_system.rebuild(&mut graph);
        network.cch_graph = CchGraph::build(&graph);
        let mut allocator = BuildingAllocator::new();
        let asset = register_test_asset(&mut allocator, "test", "chain", ZoneClass::Commercial);
        for (edge, x) in [(0, 0.0), (0, 900.0), (2, 3_100.0), (2, 3_900.0)] {
            let mut building = make_building(x, ZoneType::Commercial, &asset, 50.0);
            building.edge_idx = edge;
            allocator.buildings.push(building);
        }
        allocator.rebuild_zone_index();
        allocator.rebuild_entrance_cache(&graph, &network.lane_system);
        let (agents, mut parking, car) = one_car_town(&mut allocator, &network, &graph, 0);
        let count = &agents.pathfind_count;
        for bay in 0..4 {
            stand_car(&mut parking, car, &allocator, bay);
            let actual = ResidentMobility::for_agent(&parking, &agents, 0);
            let mut variants = vec![actual, actual, actual];
            variants[1].eligible = false;
            variants[2].car = Handle::NONE;
            variants[2].eligible = false;
            variants.extend((0..4).filter_map(|home| {
                ResidentMobility::assumed_at_home(&parking, &agents, 0, home, &allocator)
            }));
            for m in &variants {
                for (home, store) in (0..4).flat_map(|h| (0..4).map(move |s| (h, s))) {
                    let round = m.round_trip(home, store, &allocator, &network, &graph, count);
                    let chain = m.chain_seconds(home, store, home, &allocator, &network, &graph, count);
                    assert_eq!(round, chain.is_some(), "bay {bay} home {home} store {store} walk {walkable}");
                    seen[usize::from(round)][usize::from(walkable || (home < 2) == (store < 2))] += 1;
                }
            }
            // A trip on to a third building, against the car really moved to the bay it books.
            for (origin, via, end) in [(0, 3, 1), (1, 2, 0), (3, 1, 2), (2, 0, 3), (0, 1, 3)] {
                stand_car(&mut parking, car, &allocator, bay);
                let m = ResidentMobility::for_agent(&parking, &agents, 0);
                let chain = m.chain_seconds(origin, via, end, &allocator, &network, &graph, count);
                let Some(first) = m.seconds(origin, via, &allocator, &network, &graph, count) else {
                    assert_eq!(chain, None);
                    continue;
                };
                let quote = m.car_quote(origin, via, &allocator, &network, &graph, count);
                let mut on_foot = m;
                on_foot.eligible = false;
                let walk = on_foot.seconds(origin, via, &allocator, &network, &graph, count);
                if quote.is_some() && walk != Some(first) {
                    driven_legs += 1;
                    stand_car(&mut parking, car, &allocator, via);
                }
                let m = ResidentMobility::for_agent(&parking, &agents, 0);
                let second = m.seconds(via, end, &allocator, &network, &graph, count);
                assert_eq!(chain, second.map(|second| first + second), "bay {bay}: {origin} {via} {end}");
            }
        }
    }
    let [[refused_drive, refused_walk], [driven, walked]] = seen;
    assert!(refused_drive > 0 && driven > 0 && walked > 0, "{seen:?}");
    assert_eq!(refused_walk, 0, "a walkable round trip always holds");
    assert!(driven_legs > 0);
}

// `ECON-38`: the worker is the first member in agent order at work, free to shop, whose shift
// ends within the hour; the minutes are the scheduler's shift end.
#[test]
fn the_worker_who_shops_is_the_first_member_whose_shift_ends_within_the_hour() {
    use super::super::worker_shopping::{WORKER_TRIP_MINUTES, WorkerShift};
    let mut world = car_away_world(2_500.0);
    let second = world.agents.spawn_housed_agent(0, 0.0, 0.0);
    world.agents.assign_household_id(second, 0);
    let first = world.driver;
    for member in [first, second] {
        world.agents.current_building[member] = 1;
        world.agents.work_building[member] = 1;
        world.agents.activity[member] = ACTIVITY_WORK;
        world.agents.cached_schedule_work_building[member] = 1;
        world.agents.cached_work_profile_index[member] = 0;
        world.agents.cached_commute_minutes[member] = 20;
    }
    let tuning = load_runtime_economy_tuning().unwrap();
    let catalog = load_runtime_economy_catalog().unwrap();
    let pick = |world: &CarAwayWorld, minute| {
        WorkerShift { clock: &tuning.operational_clock, catalog: &catalog, minute }.first_worker(
            &world.agents, &world.allocator, 0, &world.households.households[0],
        )
    };
    let end = |world: &CarAwayWorld| {
        (0..1_440)
            .find(|&m| pick(world, m).is_some() && pick(world, m + 1).is_none())
            .unwrap()
            + 1
    };
    // Each member's own shift end, alone at work.
    world.agents.activity[second] = ACTIVITY_HOME;
    let first_end = end(&world);
    world.agents.activity[second] = ACTIVITY_WORK;
    world.agents.activity[first] = ACTIVITY_HOME;
    // The three-shift profile's morning shift ends hours before the first member's day shift.
    world.agents.cached_work_profile_index[second] = 1;
    let second_end = (0..200)
        .find_map(|seed| {
            world.agents.schedule_seed[second] = seed;
            let second_end = end(&world);
            (second_end + 120 <= first_end && first_end - second_end < 400).then_some(second_end)
        })
        .expect("an earlier shift end");
    world.agents.activity[first] = ACTIVITY_WORK;
    let hour = WORKER_TRIP_MINUTES as u16;
    assert_eq!(pick(&world, second_end - 1), Some(second));
    assert_eq!(pick(&world, second_end - hour), Some(second), "the first member's shift ends later");
    assert_eq!(pick(&world, second_end - hour - 1), None, "no shift ends within the hour");
    world.agents.cached_work_profile_index[second] = 0;
    world.agents.schedule_seed[second] = world.agents.schedule_seed[first];
    assert_eq!(pick(&world, first_end - 10), Some(first), "agent order");
    assert_eq!(pick(&world, first_end), None, "kept late");

    // A member with a trip planned, on the road, a child or at home is no worker.
    world.agents.planned_target_building[first] = 0;
    assert_eq!(pick(&world, first_end - 10), Some(second));
    world.agents.planned_target_building[first] = usize::MAX;
    world.agents.transit[first] = crate::simulation::economy::agents::TRANSIT_NETWORK;
    assert_eq!(pick(&world, first_end - 10), Some(second));
    world.agents.transit[first] = crate::simulation::economy::agents::TRANSIT_IN_BUILDING;
    world.agents.age_group[first] = crate::simulation::economy::agents::AGE_CHILD;
    assert_eq!(pick(&world, first_end - 10), Some(second));
    world.agents.current_building[second] = 0;
    assert_eq!(pick(&world, first_end - 10), None);
}

// `ECON-62`: a member at work in the church's hours is served at no hourly ask of the day; one
// without work is at some, whatever minute the asks fall on, and so is one on any of the three
// shifts with asks half past the hour: the early shift comes home at most two hours before the
// doors close, asks half an hour later, may leave 75 minutes after that and is served a minute
// after it arrives. In the morning only the early shift of the three is away.
#[test]
fn only_a_member_off_work_in_the_churchs_hours_is_served_food_aid() {
    use super::super::food_aid::ChurchService;
    use super::super::worker_shopping::WorkerShift;
    let mut world = car_away_world(2_500.0);
    let member = world.driver;
    world.agents.cached_schedule_work_building[member] = 1;
    world.agents.cached_commute_minutes[member] = 20;
    let tuning = load_runtime_economy_tuning().unwrap();
    let catalog = load_runtime_economy_catalog().unwrap();
    let aid = catalog.profile_for_id("churchyard_basic").unwrap().food_aid.unwrap();
    assert_eq!((aid.open_minute, aid.close_minute), (600, 960));
    let shift = WorkerShift { clock: &tuning.operational_clock, catalog: &catalog, minute: 0 };
    // Five workers serve a family a minute.
    let five = ChurchService { aid, an_hour: aid.serves_per_hour(5), ahead: 0 };
    let asks_at = |world: &CarAwayWorld, asks: u16, trip: u32, church: &ChurchService, morning| {
        church.leaves(asks, trip, 7, morning).is_some_and(|leaves| {
            let arrives = leaves.latest + trip;
            shift.reaches_food_aid(&world.agents, &world.allocator, member, asks, arrives, church)
        })
    };
    let served = |world: &CarAwayWorld, ask: u16, trip: u32, morning: bool| {
        (0..24_u16).any(|hour| asks_at(world, ask + hour * 60, trip, &five, morning))
    };
    let works = |world: &CarAwayWorld, minute| {
        crate::simulation::economy::agents::tick::agent_out_for_work(
            &world.agents, member, &world.allocator, &tuning.operational_clock, &catalog, minute,
        )
    };
    let mut early = 0;
    for seed in 0..300 {
        world.agents.schedule_seed[member] = seed;
        for ask in [0, 30, 59] {
            for (work, profile, comes) in [(1, 0, false), (1, 1, true), (usize::MAX, 0, true)] {
                if profile == 1 && ask != 30 {
                    continue;
                }
                world.agents.work_building[member] = work;
                world.agents.cached_work_profile_index[member] = profile;
                let what = format!("seed {seed} ask {ask} profile {profile}");
                assert_eq!(served(&world, ask, 13, false), comes, "{what}");
                let away = profile == 1 && works(&world, 600);
                early += u32::from(away);
                assert_eq!(served(&world, ask, 13, true), comes && !away, "{what} in the morning");
            }
        }
    }
    assert!(early > 0);
    // Without work the longest way is the one from an ask at 06:00, left as late as the pacing may,
    // and served a minute after the arrival (`ECON-62`'s time test since the line), and longer in
    // the morning, when it leaves by 06:30.
    assert!(served(&world, 0, 523, false) && !served(&world, 0, 524, false));
    assert!(served(&world, 0, 568, true) && !served(&world, 0, 569, true));
    let at = |world: &CarAwayWorld, asks: u16, trip: u32, church: &ChurchService| {
        asks_at(world, asks, trip, church, false)
    };
    let one = ChurchService { aid, an_hour: aid.serves_per_hour(1), ahead: 0 };
    assert!(at(&world, 360, 519, &one) && !at(&world, 360, 520, &one));
    // A line that is gone when it arrives costs nothing, and one that is not takes a minute for
    // each family ahead, or five with one worker left: from the opening on, or from now.
    let ahead = |church: ChurchService, ahead| ChurchService { ahead, ..church };
    assert!(at(&world, 360, 523, &ahead(five, 100)) && !at(&world, 360, 524, &ahead(five, 100)));
    assert!(at(&world, 360, 14, &ahead(five, 358)) && !at(&world, 360, 14, &ahead(five, 359)));
    assert!(at(&world, 360, 14, &ahead(one, 70)) && !at(&world, 360, 14, &ahead(one, 71)));
    assert!(at(&world, 700, 14, &ahead(five, 258)) && !at(&world, 700, 14, &ahead(five, 259)));
    assert_eq!(ahead(five, 100).served_at(700, 750), Some(801));
    assert_eq!(ahead(five, 100).served_at(700, 850), Some(851));

    // One who asks before an early shift and would be served after it is at work in between.
    world.agents.work_building[member] = 1;
    world.agents.cached_work_profile_index[member] = 1;
    world.agents.cached_commute_minutes[member] = 1;
    let long = ahead(one, 65);
    let mut before_a_shift = 0;
    for seed in 0..300 {
        world.agents.schedule_seed[member] = seed;
        if !works(&world, 360) && !works(&world, 930) && works(&world, 700) {
            before_a_shift += 1;
            assert!(!at(&world, 360, 14, &long), "seed {seed} stands in line in its shift");
        }
    }
    assert!(before_a_shift > 0);
}

// `ECON-62`: whenever in the hour a family asks, and also when its asks slip by minutes, exactly
// one ask of a day sends its shopper in the morning, from any first ask that is not too late for
// it: never before 06:00, to arrive from 08:00 until the hand-out begins at 10:00 however the
// departure is levelled, and spread evenly over that time. A way too long for it leaves first.
#[test]
fn a_family_asks_once_and_gathers_before_the_hand_out() {
    use super::super::food_aid::ChurchService;
    let catalog = load_runtime_economy_catalog().unwrap();
    let aid = catalog.profile_for_id("churchyard_basic").unwrap().food_aid.unwrap();
    let church = ChurchService { aid, an_hour: aid.serves_per_hour(5), ahead: 0 };
    let mut half_hours = [0_u32; 4];
    for trip in [1, 13, 100, 209, 210, 300, 568] {
        for (key, ask, slips) in
            (0..300_u64).flat_map(|key| [0, 17, 59].map(|ask| (key, ask, 0)).into_iter().chain([(key, 5, 1)]))
        {
            let asks: Vec<u16> = (0..24).map(|hour| ask + hour * (60 + slips)).collect();
            for first in 0..asks.len() {
                let sent: Vec<_> = asks[first..]
                    .iter()
                    .filter_map(|&asks| Some((asks, church.leaves(asks, trip, key, true)?)))
                    .collect();
                let due = church.morning_departure(asks[first], trip, key).is_some();
                assert_eq!(!sent.is_empty(), due, "trip {trip} key {key} from {}", asks[first]);
                let Some(&(asks, leaves)) = sent.first() else {
                    continue;
                };
                let minute = leaves.morning.expect("a morning's departure");
                assert_eq!(leaves.latest, minute + 15);
                assert!(minute - 15 >= 360 && minute - 15 > u32::from(asks), "{minute} at {asks}");
                if trip > 209 {
                    assert_eq!(minute, 375);
                } else {
                    let arrives = minute + trip;
                    assert!(arrives - 15 >= 480 && arrives + 15 < 600, "arrives {arrives}");
                    if trip == 13 && first == 0 && ask == 0 {
                        half_hours[(arrives as usize - 480) / 30] += 1;
                    }
                }
            }
        }
    }
    // Levelled by a quarter of an hour either way, the first and last quarters get theirs too.
    assert_eq!(half_hours.iter().sum::<u32>(), 300);
    assert!((45..=55).contains(&half_hours[0]) && (45..=55).contains(&half_hours[3]), "{half_hours:?}");
    assert!((95..=105).contains(&half_hours[1]) && (95..=105).contains(&half_hours[2]), "{half_hours:?}");
}

#[test]
fn unreachable_store_does_not_reserve_household_supplies() {
    let household = Household {
        home_building_id: 0,
        power_arrears: Default::default(),
        budget: 300.0,
        stock: 0.0,
        member_count: 2,
        child_count: 0,
        adult_count: 2,
        employed_adults: 0,
        unemployed_schooled: [0; 2],
        gross_daily_wages: 0.0,
        shopping_has_car: false,
        elder_count: 0,
        consumption_rate: 1.0,
        stock_days: 0.0,
        replenishment_state: REPLENISHMENT_NEEDS,
        cooldown_hours: 0,
        replenishment_failure_count: 0,
        reserved_store_building_id: usize::MAX,
        reserved_amount: 0.0,
        reserved_total_cost: 0.0,
        shopping_agent: crate::simulation::economy::agents::AgentHandle::NONE,
        shopping_timeout_hours_remaining: 0,
        supply_store: usize::MAX,
        stay_failure_days: 0,
        unhoused_days_elapsed: 0,
        replenishment_offset_hours: 0,
        unemployment_days_elapsed: 0,
        food_aid: Default::default(),
    };
    let (mut households, mut allocator, mut agents, mut network, _graph) =
        setup_replenishment_world(
            household,
            "unreachable_res",
            "unreachable_com",
            50.0,
            1_000.0,
        );

    let mut graph = RegionGraph::new();
    let h0 = graph.add_node(Vector3::new(-100.0, 0.0, 0.0), NodeType::Junction);
    let h1 = graph.add_node(Vector3::new(100.0, 0.0, 0.0), NodeType::Junction);
    let s0 = graph.add_node(Vector3::new(900.0, 0.0, 0.0), NodeType::Junction);
    let s1 = graph.add_node(Vector3::new(1_100.0, 0.0, 0.0), NodeType::Junction);
    graph.add_edge(make_road_edge(h0, h1, -100.0, 100.0));
    graph.add_edge(make_road_edge(s0, s1, 900.0, 1_100.0));
    graph.rebuild_adjacency_list();
    network.lane_system.rebuild(&mut graph);
    network.cch_graph = CchGraph::build(&graph);
    allocator.buildings[0].edge_idx = 0;
    allocator.buildings[1].edge_idx = 1;
    allocator.rebuild_entrance_cache(&graph, &network.lane_system);

    households.run_household_replenishment(&mut agents, &mut allocator, &network, &graph, 0);

    let catalog = load_runtime_economy_catalog().expect("runtime economy catalog");
    let household_supplies = catalog
        .resource_runtime_id_for_id("household_supplies")
        .expect("household supplies resource");
    assert_eq!(
        households.households[0].replenishment_state,
        REPLENISHMENT_COOLDOWN
    );
    assert_eq!(households.households[0].replenishment_failure_count, 1);
    assert_eq!(
        households.households[0].reserved_store_building_id,
        usize::MAX
    );
    assert_eq!(households.households[0].budget, 300.0);
    assert_eq!(
        allocator.buildings[1].inventory_units(household_supplies),
        50.0
    );
}

#[test]
fn deserted_store_cannot_sell_household_supplies() {
    let household = Household {
        home_building_id: 0,
        power_arrears: Default::default(),
        budget: 300.0,
        stock: 0.0,
        member_count: 2,
        child_count: 0,
        adult_count: 2,
        employed_adults: 0,
        unemployed_schooled: [0; 2],
        gross_daily_wages: 0.0,
        shopping_has_car: false,
        elder_count: 0,
        consumption_rate: 1.0,
        stock_days: 0.0,
        replenishment_state: REPLENISHMENT_NEEDS,
        cooldown_hours: 0,
        replenishment_failure_count: 0,
        reserved_store_building_id: usize::MAX,
        reserved_amount: 0.0,
        reserved_total_cost: 0.0,
        shopping_agent: crate::simulation::economy::agents::AgentHandle::NONE,
        shopping_timeout_hours_remaining: 0,
        supply_store: usize::MAX,
        stay_failure_days: 0,
        unhoused_days_elapsed: 0,
        replenishment_offset_hours: 0,
        unemployment_days_elapsed: 0,
        food_aid: Default::default(),
    };
    let (mut households, mut allocator, mut agents, network, graph) =
        setup_replenishment_world(household, "deserted_res", "deserted_store", 50.0, 20.0);
    allocator.buildings[1].is_deserted = true;
    allocator.rebuild_zone_index();

    households.run_household_replenishment(&mut agents, &mut allocator, &network, &graph, 0);

    let catalog = load_runtime_economy_catalog().expect("runtime economy catalog");
    let household_supplies = catalog
        .resource_runtime_id_for_id("household_supplies")
        .expect("household supplies resource");
    assert_eq!(
        households.households[0].replenishment_state,
        REPLENISHMENT_COOLDOWN
    );
    assert_eq!(
        households.households[0].reserved_store_building_id,
        usize::MAX
    );
    assert_eq!(
        allocator.buildings[1].inventory_units(household_supplies),
        50.0
    );
}

#[test]
fn repeated_replenishment_failures_become_terminal_shortage() {
    let tuning = load_runtime_economy_tuning().expect("runtime economy tuning");
    let household = Household {
        home_building_id: 0,
        power_arrears: Default::default(),
        budget: 300.0,
        stock: 0.0,
        member_count: 2,
        child_count: 0,
        adult_count: 2,
        employed_adults: 0,
        unemployed_schooled: [0; 2],
        gross_daily_wages: 0.0,
        shopping_has_car: false,
        elder_count: 0,
        consumption_rate: 1.0,
        stock_days: 0.0,
        replenishment_state: REPLENISHMENT_NEEDS,
        cooldown_hours: 0,
        replenishment_failure_count: tuning
            .operational_clock
            .household_replenishment_terminal_failure_count
            .saturating_sub(1),
        reserved_store_building_id: usize::MAX,
        reserved_amount: 0.0,
        reserved_total_cost: 0.0,
        shopping_agent: crate::simulation::economy::agents::AgentHandle::NONE,
        shopping_timeout_hours_remaining: 0,
        supply_store: usize::MAX,
        stay_failure_days: 0,
        unhoused_days_elapsed: 0,
        replenishment_offset_hours: 0,
        unemployment_days_elapsed: 0,
        food_aid: Default::default(),
    };
    let (mut households, mut allocator, mut agents, network, graph) =
        setup_replenishment_world(household, "terminal_res", "terminal_store", 0.0, 20.0);

    households.run_household_replenishment(&mut agents, &mut allocator, &network, &graph, 0);

    assert_eq!(
        households.households[0].replenishment_state,
        REPLENISHMENT_FAILED_TERMINAL
    );
    assert_eq!(households.households[0].cooldown_hours, 0);
}

#[test]
fn household_waits_without_reservation_when_no_member_is_home() {
    let household = Household {
        home_building_id: 0,
        power_arrears: Default::default(),
        budget: 300.0,
        stock: 0.0,
        member_count: 2,
        child_count: 0,
        adult_count: 2,
        employed_adults: 0,
        unemployed_schooled: [0; 2],
        gross_daily_wages: 0.0,
        shopping_has_car: false,
        elder_count: 0,
        consumption_rate: 1.0,
        stock_days: 0.0,
        replenishment_state: REPLENISHMENT_NEEDS,
        cooldown_hours: 0,
        replenishment_failure_count: 0,
        reserved_store_building_id: usize::MAX,
        reserved_amount: 0.0,
        reserved_total_cost: 0.0,
        shopping_agent: crate::simulation::economy::agents::AgentHandle::NONE,
        shopping_timeout_hours_remaining: 0,
        supply_store: usize::MAX,
        stay_failure_days: 0,
        unhoused_days_elapsed: 0,
        replenishment_offset_hours: 0,
        unemployment_days_elapsed: 0,
        food_aid: Default::default(),
    };
    let (mut households, mut allocator, mut agents, network, graph) =
        setup_replenishment_world(household, "waiting_res", "waiting_store", 50.0, 20.0);
    agents.transit[0] = TRANSIT_ACCESS_INGRESS;
    agents.current_building[0] = usize::MAX;

    households.run_household_replenishment(&mut agents, &mut allocator, &network, &graph, 0);

    let catalog = load_runtime_economy_catalog().expect("runtime economy catalog");
    let household_supplies = catalog
        .resource_runtime_id_for_id("household_supplies")
        .expect("household supplies resource");
    assert_eq!(
        households.households[0].replenishment_state,
        REPLENISHMENT_WAITING_FOR_SHOPPER
    );
    assert_eq!(households.households[0].budget, 300.0);
    assert_eq!(
        allocator.buildings[1].inventory_units(household_supplies),
        50.0
    );

    arrive_agent_at_building(&mut agents, 0, 0, 0);
    households.run_household_replenishment(&mut agents, &mut allocator, &network, &graph, 1);
    assert_eq!(
        households.households[0].replenishment_state,
        REPLENISHMENT_SHOPPING_TO_STORE
    );
}

#[test]
fn canceled_shopping_to_store_restores_reserved_store_inventory() {
    let mut household = Household {
        home_building_id: 0,
        power_arrears: Default::default(),
        budget: 0.0,
        stock: 0.0,
        member_count: 2,
        child_count: 0,
        adult_count: 2,
        employed_adults: 0,
        unemployed_schooled: [0; 2],
        gross_daily_wages: 0.0,
        shopping_has_car: false,
        elder_count: 0,
        consumption_rate: 1.0,
        stock_days: 0.0,
        replenishment_state: REPLENISHMENT_SHOPPING_TO_STORE,
        cooldown_hours: 0,
        replenishment_failure_count: 0,
        reserved_store_building_id: 1,
        reserved_amount: 5.0,
        reserved_total_cost: 10.0,
        shopping_agent: crate::simulation::economy::agents::AgentHandle::NONE,
        shopping_timeout_hours_remaining: 8,
        supply_store: usize::MAX,
        stay_failure_days: 0,
        unhoused_days_elapsed: 0,
        replenishment_offset_hours: 0,
        unemployment_days_elapsed: 0,
        food_aid: Default::default(),
    };
    let (mut households, mut allocator, mut agents, network, graph) =
        setup_replenishment_world(household.clone(), "cancel_res", "cancel_store", 0.0, 20.0);
    household.shopping_agent = agents.agent_handle(0);
    households.households[0] = household;
    allocator.buildings[1].is_deserted = true;
    allocator.rebuild_zone_index();

    let catalog = load_runtime_economy_catalog().expect("runtime economy catalog");
    let household_supplies = catalog
        .resource_runtime_id_for_id("household_supplies")
        .expect("household supplies resource");

    households.run_household_replenishment(&mut agents, &mut allocator, &network, &graph, 0);

    assert_eq!(
        households.households[0].replenishment_state,
        REPLENISHMENT_COOLDOWN
    );
    assert_eq!(households.households[0].budget, 10.0);
    assert_eq!(
        allocator.buildings[1].inventory_units(household_supplies),
        5.0
    );
    assert_eq!(agents.planned_target_building[0], usize::MAX);
}

#[test]
fn shopping_deadlines_allow_physical_travel_before_bounded_delay() {
    let household = make_household(0, 1, 30.0, 0.0);
    let (mut households, mut allocator, mut agents, network, graph) =
        setup_replenishment_world(household, "travel_home", "travel_store", 50.0, 900.0);
    agents.has_car[0] = false;
    let allowance = load_runtime_economy_tuning()
        .unwrap()
        .operational_clock
        .household_shopping_leg_timeout_hours;
    households.run_household_replenishment(&mut agents, &mut allocator, &network, &graph, 0);
    assert_eq!(
        households.households[0].replenishment_state,
        REPLENISHMENT_SHOPPING_TO_STORE
    );
    assert!(households.households[0].shopping_timeout_hours_remaining > allowance);
    for _ in 0..allowance {
        households.run_household_replenishment(&mut agents, &mut allocator, &network, &graph, 0);
    }
    assert_eq!(
        households.households[0].replenishment_state,
        REPLENISHMENT_SHOPPING_TO_STORE
    );
    arrive_agent_at_building(&mut agents, 0, 1, 2);
    households.run_household_replenishment(&mut agents, &mut allocator, &network, &graph, 0);
    assert_eq!(
        households.households[0].replenishment_state,
        REPLENISHMENT_SHOPPING_RETURNING
    );
    assert!(households.households[0].shopping_timeout_hours_remaining > allowance);
    for _ in 0..allowance {
        households.run_household_replenishment(&mut agents, &mut allocator, &network, &graph, 0);
    }
    assert_eq!(
        households.households[0].replenishment_state,
        REPLENISHMENT_SHOPPING_RETURNING
    );
    arrive_agent_at_building(&mut agents, 0, 0, 0);
    households.run_household_replenishment(&mut agents, &mut allocator, &network, &graph, 0);
    assert_eq!(
        households.households[0].replenishment_state,
        REPLENISHMENT_FULFILLED
    );
    assert!(households.households[0].stock > 0.0);
}

#[test]
fn shopping_timeout_restores_pre_pickup_reservation() {
    let mut household = Household {
        home_building_id: 0,
        power_arrears: Default::default(),
        budget: 0.0,
        stock: 0.0,
        member_count: 2,
        child_count: 0,
        adult_count: 2,
        employed_adults: 0,
        unemployed_schooled: [0; 2],
        gross_daily_wages: 0.0,
        shopping_has_car: false,
        elder_count: 0,
        consumption_rate: 1.0,
        stock_days: 0.0,
        replenishment_state: REPLENISHMENT_SHOPPING_TO_STORE,
        cooldown_hours: 0,
        replenishment_failure_count: 0,
        reserved_store_building_id: 1,
        reserved_amount: 5.0,
        reserved_total_cost: 10.0,
        shopping_agent: crate::simulation::economy::agents::AgentHandle::NONE,
        shopping_timeout_hours_remaining: 1,
        supply_store: usize::MAX,
        stay_failure_days: 0,
        unhoused_days_elapsed: 0,
        replenishment_offset_hours: 0,
        unemployment_days_elapsed: 0,
        food_aid: Default::default(),
    };
    let (mut households, mut allocator, mut agents, network, graph) =
        setup_replenishment_world(household.clone(), "timeout_res", "timeout_store", 0.0, 20.0);
    household.shopping_agent = agents.agent_handle(0);
    households.households[0] = household;

    let catalog = load_runtime_economy_catalog().expect("runtime economy catalog");
    let household_supplies = catalog
        .resource_runtime_id_for_id("household_supplies")
        .expect("household supplies resource");

    households.run_household_replenishment(&mut agents, &mut allocator, &network, &graph, 0);

    assert_eq!(
        households.households[0].replenishment_state,
        REPLENISHMENT_COOLDOWN
    );
    assert_eq!(households.households[0].replenishment_failure_count, 1);
    assert_eq!(households.households[0].budget, 10.0);
    assert_eq!(
        allocator.buildings[1].inventory_units(household_supplies),
        5.0
    );
}

#[test]
fn invalidating_home_restores_pre_pickup_store_reservation() {
    let mut household = Household {
        home_building_id: 0,
        power_arrears: Default::default(),
        budget: 0.0,
        stock: 0.0,
        member_count: 2,
        child_count: 0,
        adult_count: 2,
        employed_adults: 0,
        unemployed_schooled: [0; 2],
        gross_daily_wages: 0.0,
        shopping_has_car: false,
        elder_count: 0,
        consumption_rate: 1.0,
        stock_days: 0.0,
        replenishment_state: REPLENISHMENT_SHOPPING_TO_STORE,
        cooldown_hours: 0,
        replenishment_failure_count: 0,
        reserved_store_building_id: 1,
        reserved_amount: 5.0,
        reserved_total_cost: 10.0,
        shopping_agent: crate::simulation::economy::agents::AgentHandle::NONE,
        shopping_timeout_hours_remaining: 8,
        supply_store: usize::MAX,
        stay_failure_days: 0,
        unhoused_days_elapsed: 0,
        replenishment_offset_hours: 0,
        unemployment_days_elapsed: 0,
        food_aid: Default::default(),
    };
    let (mut households, mut allocator, mut agents, _network, _graph) = setup_replenishment_world(
        household.clone(),
        "home_removed_res",
        "home_removed_store",
        0.0,
        20.0,
    );
    household.shopping_agent = agents.agent_handle(0);
    households.households[0] = household;

    let catalog = load_runtime_economy_catalog().expect("runtime economy catalog");
    let household_supplies = catalog
        .resource_runtime_id_for_id("household_supplies")
        .expect("household supplies resource");

    households.invalidate_building(0, &mut allocator);

    assert_eq!(households.households[0].home_building_id, usize::MAX);
    assert_eq!(
        households.households[0].replenishment_state,
        REPLENISHMENT_COOLDOWN
    );
    assert_eq!(households.households[0].replenishment_failure_count, 1);
    assert_eq!(households.households[0].budget, 10.0);
    assert_eq!(
        allocator.buildings[1].inventory_units(household_supplies),
        5.0
    );
}

#[test]
fn terminal_replenishment_shortage_retries_on_normal_cadence() {
    let tuning = load_runtime_economy_tuning().expect("runtime economy tuning");
    let household = Household {
        home_building_id: 0,
        power_arrears: Default::default(),
        budget: 300.0,
        stock: 0.0,
        member_count: 2,
        child_count: 0,
        adult_count: 2,
        employed_adults: 0,
        unemployed_schooled: [0; 2],
        gross_daily_wages: 0.0,
        shopping_has_car: false,
        elder_count: 0,
        consumption_rate: 1.0,
        stock_days: 0.0,
        replenishment_state: REPLENISHMENT_FAILED_TERMINAL,
        cooldown_hours: 0,
        replenishment_failure_count: tuning
            .operational_clock
            .household_replenishment_terminal_failure_count,
        reserved_store_building_id: usize::MAX,
        reserved_amount: 0.0,
        reserved_total_cost: 0.0,
        shopping_agent: crate::simulation::economy::agents::AgentHandle::NONE,
        shopping_timeout_hours_remaining: 0,
        supply_store: usize::MAX,
        stay_failure_days: 0,
        unhoused_days_elapsed: 0,
        replenishment_offset_hours: 0,
        unemployment_days_elapsed: 0,
        food_aid: Default::default(),
    };
    let (mut households, mut allocator, mut agents, network, graph) = setup_replenishment_world(
        household,
        "terminal_retry_res",
        "terminal_retry_com",
        50.0,
        20.0,
    );

    households.run_household_replenishment(&mut agents, &mut allocator, &network, &graph, 0);

    assert_eq!(
        households.households[0].replenishment_state,
        REPLENISHMENT_SHOPPING_TO_STORE
    );
}

#[test]
fn store_losing_household_supply_profile_before_pickup_restores_reservation() {
    let mut household = Household {
        home_building_id: 0,
        power_arrears: Default::default(),
        budget: 0.0,
        stock: 0.0,
        member_count: 2,
        child_count: 0,
        adult_count: 2,
        employed_adults: 0,
        unemployed_schooled: [0; 2],
        gross_daily_wages: 0.0,
        shopping_has_car: false,
        elder_count: 0,
        consumption_rate: 1.0,
        stock_days: 0.0,
        replenishment_state: REPLENISHMENT_SHOPPING_TO_STORE,
        cooldown_hours: 0,
        replenishment_failure_count: 0,
        reserved_store_building_id: 1,
        reserved_amount: 5.0,
        reserved_total_cost: 10.0,
        shopping_agent: crate::simulation::economy::agents::AgentHandle::NONE,
        shopping_timeout_hours_remaining: 8,
        supply_store: usize::MAX,
        stay_failure_days: 0,
        unhoused_days_elapsed: 0,
        replenishment_offset_hours: 0,
        unemployment_days_elapsed: 0,
        food_aid: Default::default(),
    };
    let (mut households, mut allocator, mut agents, network, graph) = setup_replenishment_world(
        household.clone(),
        "profile_lost_res",
        "profile_lost_com",
        0.0,
        20.0,
    );
    household.shopping_agent = agents.agent_handle(0);
    households.households[0] = household;
    allocator.buildings[1].economy_profile_runtime_id = 0;

    let catalog = load_runtime_economy_catalog().expect("runtime economy catalog");
    let household_supplies = catalog
        .resource_runtime_id_for_id("household_supplies")
        .expect("household supplies resource");

    households.run_household_replenishment(&mut agents, &mut allocator, &network, &graph, 0);

    assert_eq!(
        households.households[0].replenishment_state,
        REPLENISHMENT_COOLDOWN
    );
    assert_eq!(households.households[0].budget, 10.0);
    assert_eq!(
        allocator.buildings[1].inventory_units(household_supplies),
        5.0
    );
}

// One restock of an empty household of two with `budget`, at a gross price of 27 + 8 % = 29.16.
fn restock_with_budget(budget: f32) -> Household {
    let household = Household {
        home_building_id: 0,
        power_arrears: Default::default(),
        budget,
        stock: 0.0,
        member_count: 2,
        child_count: 0,
        adult_count: 2,
        employed_adults: 0,
        unemployed_schooled: [0; 2],
        gross_daily_wages: 0.0,
        shopping_has_car: false,
        elder_count: 0,
        consumption_rate: 1.0,
        stock_days: 0.0,
        replenishment_state: REPLENISHMENT_NEEDS,
        cooldown_hours: 0,
        replenishment_failure_count: 0,
        reserved_store_building_id: usize::MAX,
        reserved_amount: 0.0,
        reserved_total_cost: 0.0,
        shopping_agent: crate::simulation::economy::agents::AgentHandle::NONE,
        shopping_timeout_hours_remaining: 0,
        supply_store: usize::MAX,
        stay_failure_days: 0,
        unhoused_days_elapsed: 0,
        replenishment_offset_hours: 0,
        unemployment_days_elapsed: 0,
        food_aid: Default::default(),
    };
    let (mut households, mut allocator, mut agents, network, graph) =
        setup_replenishment_world(household, "budget_res", "budget_store", 50.0, 20.0);
    households.run_household_operational_hour(&mut agents, &mut allocator, &network, &graph, 0, 0.08);
    households.households.remove(0)
}

// `ECON-46`: 59 / 29.16 units times 29.16 rounds to 59.000004 in f32; the cost is at most the budget.
#[test]
fn a_budget_that_the_rounded_cost_exceeds_is_spent_whole() {
    let h = restock_with_budget(59.0);
    assert_eq!(h.replenishment_state, REPLENISHMENT_SHOPPING_TO_STORE);
    assert_eq!((h.reserved_amount, h.reserved_total_cost), (59.0 / 29.16, 59.0));
    assert_eq!(h.budget, 0.0);
}

#[test]
fn a_budget_of_zero_or_below_buys_nothing() {
    for budget in [0.0, -10.0] {
        let h = restock_with_budget(budget);
        assert_eq!((h.reserved_amount, h.reserved_total_cost, h.budget), (0.0, 0.0, budget));
        assert_eq!(h.replenishment_failure_count, 1);
    }
}

#[test]
fn low_stock_household_can_buy_affordable_partial_restock() {
    let catalog = load_runtime_economy_catalog().expect("runtime economy catalog");
    let unit_price = catalog
        .profile_for_id("grocery_basic")
        .expect("grocery starter profile")
        .unit_price_currency;
    let tuning = load_runtime_economy_tuning().expect("runtime economy tuning");
    let partial_units = 5.0;

    let household = Household {
        home_building_id: 0,
        power_arrears: Default::default(),
        budget: partial_units * unit_price * (1.0 + tuning.fiscal.household_vat_rate),
        stock: 0.0,
        member_count: 2,
        child_count: 0,
        adult_count: 2,
        employed_adults: 0,
        unemployed_schooled: [0; 2],
        gross_daily_wages: 0.0,
        shopping_has_car: false,
        elder_count: 0,
        consumption_rate: 1.0,
        stock_days: 0.0,
        replenishment_state: REPLENISHMENT_NEEDS,
        cooldown_hours: 0,
        replenishment_failure_count: 0,
        reserved_store_building_id: usize::MAX,
        reserved_amount: 0.0,
        reserved_total_cost: 0.0,
        shopping_agent: crate::simulation::economy::agents::AgentHandle::NONE,
        shopping_timeout_hours_remaining: 0,
        supply_store: usize::MAX,
        stay_failure_days: 0,
        unhoused_days_elapsed: 0,
        replenishment_offset_hours: 0,
        unemployment_days_elapsed: 0,
        food_aid: Default::default(),
    };
    let (mut households, mut allocator, mut agents, network, graph) = setup_replenishment_world(
        household,
        "partial_restock_res",
        "partial_restock_com",
        50.0,
        20.0,
    );

    households.run_household_replenishment(&mut agents, &mut allocator, &network, &graph, 0);

    assert_eq!(
        households.households[0].replenishment_state,
        REPLENISHMENT_SHOPPING_TO_STORE
    );
    assert!((households.households[0].reserved_amount - partial_units).abs() < f32::EPSILON);
    assert_eq!(households.households[0].budget, 0.0);

    let shopper = agents
        .resolve_agent(households.households[0].shopping_agent)
        .unwrap_or(usize::MAX);
    arrive_agent_at_building(&mut agents, shopper, 1, 2);
    households.run_household_replenishment(&mut agents, &mut allocator, &network, &graph, 0);
    arrive_agent_at_building(&mut agents, shopper, 0, 0);
    households.run_household_replenishment(&mut agents, &mut allocator, &network, &graph, 0);

    assert_eq!(
        households.households[0].replenishment_state,
        REPLENISHMENT_FULFILLED
    );
    assert!((households.households[0].stock - partial_units).abs() < f32::EPSILON);
    assert!((households.households[0].stock_days - 2.5).abs() < f32::EPSILON);
}

#[test]
fn shopping_candidates_remain_bounded_without_growing_reserved_storage() {
    use super::super::replenishment::insert_shopping_candidate;
    let mut allocator = BuildingAllocator::new();
    for idx in 0..32 {
        allocator.buildings.push(make_building(
            (idx / 2) as f32,
            ZoneType::Commercial,
            "test:shopping_candidates",
            0.0,
        ));
    }
    for limit in [0, 8, 24] {
        let mut candidates = Vec::with_capacity(limit);
        let capacity = candidates.capacity();
        for idx in (0..allocator.buildings.len()).rev() {
            insert_shopping_candidate(&mut candidates, limit, idx, 0.0, 0.0, &allocator);
            assert!(candidates.len() <= limit);
            assert_eq!(
                candidates.capacity(),
                capacity,
                "limit={limit}, candidate={idx}"
            );
        }
        assert_eq!(candidates, (0..limit).collect::<Vec<_>>());
        insert_shopping_candidate(&mut candidates, limit, 0, 0.0, 0.0, &allocator);
        insert_shopping_candidate(&mut candidates, limit, usize::MAX, 0.0, 0.0, &allocator);
        assert_eq!(candidates, (0..limit).collect::<Vec<_>>());
    }
}

#[test]
fn shopping_shortlist_matches_complete_sort_for_ties_duplicates_and_nonfinite_distances() {
    use super::super::replenishment::{insert_shopping_candidate, squared_building_distance};
    let mut allocator = BuildingAllocator::new();
    for index in 0..96 {
        let x = match index % 16 {
            0 => f32::NAN,
            1 => f32::INFINITY,
            2 => f32::NEG_INFINITY,
            _ => (index % 13) as f32 - 6.0,
        };
        allocator.buildings.push(make_building(
            x,
            ZoneType::Commercial,
            "test:shortlist",
            0.0,
        ));
    }
    for limit in [0, 1, 8, 24] {
        for stride in [1, 95, 37] {
            let mut actual = Vec::with_capacity(limit);
            let mut seen = Vec::new();
            for step in 0..192 {
                let candidate = step * stride % 96;
                insert_shopping_candidate(&mut actual, limit, candidate, -0.0, 3.0, &allocator);
                seen.push(candidate);
                seen.sort_unstable();
                seen.dedup();
                let mut expected = seen.clone();
                expected.sort_unstable_by(|&a, &b| {
                    squared_building_distance(-0.0, 3.0, &allocator.buildings[a])
                        .total_cmp(&squared_building_distance(
                            -0.0,
                            3.0,
                            &allocator.buildings[b],
                        ))
                        .then_with(|| a.cmp(&b))
                });
                expected.truncate(limit);
                assert_eq!(
                    actual, expected,
                    "limit={limit} stride={stride} step={step}"
                );
                assert_eq!(actual.capacity(), limit);
            }
        }
    }
}

#[test]
fn shortlist_pruning_matches_every_full_reachability_checked_prefix() {
    use super::super::replenishment::{insert_shopping_candidate, shopping_candidate_can_enter};
    let mut allocator = BuildingAllocator::new();
    for index in 0..384 {
        let x = match index % 97 {
            0 => f32::NAN,
            1 => f32::INFINITY,
            2 => f32::NEG_INFINITY,
            _ => (index % 131) as f32 - 65.0,
        };
        allocator.buildings.push(make_building(
            x,
            ZoneType::Commercial,
            "test:pruned_shopping",
            0.0,
        ));
    }
    let mut skipped = 0;
    for limit in [0, 1, 8, 24] {
        for stride in [1, 383, 37] {
            for reachability in [2, 7, 31, 389] {
                let mut expected = Vec::with_capacity(limit);
                let mut actual = Vec::with_capacity(limit);
                for step in 0..768 {
                    let candidate = step * stride % 384;
                    let reachable = candidate % reachability != 0;
                    if reachable {
                        insert_shopping_candidate(
                            &mut expected,
                            limit,
                            candidate,
                            -0.0,
                            3.0,
                            &allocator,
                        );
                    }
                    if shopping_candidate_can_enter(
                        &actual, limit, candidate, -0.0, 3.0, &allocator,
                    ) {
                        if reachable {
                            insert_shopping_candidate(
                                &mut actual,
                                limit,
                                candidate,
                                -0.0,
                                3.0,
                                &allocator,
                            );
                        }
                    } else {
                        skipped += 1;
                    }
                    assert_eq!(
                        actual, expected,
                        "limit={limit} stride={stride} reachability={reachability} step={step}"
                    );
                    assert_eq!(actual.capacity(), limit);
                }
            }
        }
    }
    assert!(skipped > 10_000);
}

#[test]
#[ignore = "manual matched release timing of bounded shopping destination selection"]
fn benchmark_shopping_candidate_selection() {
    use super::super::replenishment::insert_shopping_candidate;
    use std::{hint::black_box, time::Instant};
    for (limit, scanned) in [(8, 128), (24, 384)] {
        let mut allocator = BuildingAllocator::new();
        for idx in 0..scanned {
            allocator.buildings.push(make_building(
                (idx / 2) as f32,
                ZoneType::Commercial,
                "test:shopping_candidate_benchmark",
                0.0,
            ));
        }
        let mut samples = [0.0; 11];
        for sample in &mut samples {
            let mut candidates = Vec::with_capacity(limit);
            let start = Instant::now();
            for _ in 0..1_000 {
                candidates.clear();
                for idx in (0..scanned).rev() {
                    insert_shopping_candidate(
                        &mut candidates,
                        limit,
                        black_box(idx),
                        0.0,
                        0.0,
                        &allocator,
                    );
                }
                black_box(&candidates);
            }
            *sample = start.elapsed().as_secs_f64() * 1_000.0;
            assert_eq!(candidates, (0..limit).collect::<Vec<_>>());
        }
        samples.sort_by(f64::total_cmp);
        eprintln!(
            "shopping_candidates limit={limit} scanned={scanned} queries=1000 median_ms={:.3}",
            samples[5]
        );
    }
}

#[test]
fn cached_shopping_distances_match_every_reachable_shortlist_prefix() {
    use super::super::replenishment::{
        ShoppingShortlist, insert_shopping_candidate, squared_building_distance,
    };
    let mut allocator = BuildingAllocator::new();
    for idx in 0..384 {
        let x = match idx % 79 {
            0 => f32::NAN,
            1 => f32::INFINITY,
            2 => f32::NEG_INFINITY,
            _ => (idx / 2) as f32,
        };
        allocator.buildings.push(make_building(
            x,
            ZoneType::Commercial,
            "test:cached_distance",
            0.0,
        ));
    }
    fn check<const N: usize>(allocator: &BuildingAllocator) {
        for stride in [1, 383, 37] {
            for reachability in 0..4 {
                let mut shortlist = ShoppingShortlist::<N>::default();
                let mut expected = Vec::with_capacity(N);
                let mut actual = Vec::with_capacity(N);
                for step in 0..768 {
                    let candidate = step * stride % 384;
                    let distance =
                        squared_building_distance(-0.0, 3.0, &allocator.buildings[candidate]);
                    let reachable = (candidate + reachability) % 4 != 0;
                    if reachable {
                        insert_shopping_candidate(
                            &mut expected,
                            N,
                            candidate,
                            -0.0,
                            3.0,
                            allocator,
                        );
                    }
                    if let Some(position) = shortlist.insertion(candidate, distance)
                        && reachable
                    {
                        shortlist.insert(position, candidate, distance);
                    }
                    shortlist.write_to(&mut actual);
                    assert_eq!(actual, expected, "N={N} stride={stride} step={step}");
                    assert_eq!(actual.capacity(), N);
                    assert_eq!(shortlist.len(), expected.len());
                    let worst = expected.last().map_or(f32::MAX, |&id| {
                        squared_building_distance(-0.0, 3.0, &allocator.buildings[id])
                    });
                    assert_eq!(shortlist.worst_distance().to_bits(), worst.to_bits());
                }
            }
        }
    }
    check::<0>(&allocator);
    check::<1>(&allocator);
    check::<8>(&allocator);
    check::<24>(&allocator);
}

#[test]
#[ignore = "matched cached-distance comparison; excludes setup"]
fn benchmark_cached_shopping_distances() {
    use super::super::replenishment::{
        ShoppingShortlist, insert_shopping_candidate, squared_building_distance,
    };
    use std::{hint::black_box, time::Instant};
    fn run<const N: usize>() {
        let scanned = N * 16;
        let mut allocator = BuildingAllocator::new();
        for id in 0..scanned {
            allocator.buildings.push(make_building(
                (id / 2) as f32,
                ZoneType::Commercial,
                "test:cached_distance_benchmark",
                0.0,
            ));
        }
        let mut candidates = Vec::with_capacity(N);
        for sample in 0..11 {
            for cached in if sample % 2 == 0 {
                [false, true]
            } else {
                [true, false]
            } {
                let start = Instant::now();
                for _ in 0..1000 {
                    candidates.clear();
                    if cached {
                        let mut shortlist = ShoppingShortlist::<N>::default();
                        for id in (0..scanned).rev() {
                            let id = black_box(id);
                            let distance =
                                squared_building_distance(0.0, 0.0, &allocator.buildings[id]);
                            if let Some(position) = shortlist.insertion(id, distance) {
                                shortlist.insert(position, id, distance);
                            }
                        }
                        shortlist.write_to(&mut candidates);
                    } else {
                        for id in (0..scanned).rev() {
                            insert_shopping_candidate(
                                &mut candidates,
                                N,
                                black_box(id),
                                0.0,
                                0.0,
                                &allocator,
                            );
                        }
                    }
                    black_box(&candidates);
                }
                let us_per_query = start.elapsed().as_secs_f64() * 1000.0;
                assert_eq!(candidates, (0..N).collect::<Vec<_>>());
                println!(
                    "CACHED_SHOPPING {{\"limit\":{N},\"cached\":{cached},\"sample\":{sample},\"us_per_query\":{us_per_query}}}"
                );
            }
        }
    }
    run::<8>();
    run::<24>();
}

#[test]
fn routine_stock_checks_spread_evenly_over_the_check_slots() {
    // Admission hands out homes and household ids in step; the old offset kept the parity of
    // their sum, so every household of one city fell in alternate hours (`ECON-19`).
    for home_shift in [0, 1, 7, 1_000] {
        let mut slots = [0u32; 6];
        let mut hours = [false; 24];
        for hid in 0..6_000u32 {
            let offset = super::super::replenishment::stable_replenishment_offset_hours(
                hid as usize + home_shift,
                hid,
            );
            slots[usize::from(offset % 6)] += 1;
            hours[usize::from(offset)] = true;
        }
        assert!(
            hours.iter().all(|&used| used),
            "every hour of day hosts some checks"
        );
        for count in slots {
            assert!(
                (900..=1_100).contains(&count),
                "uneven check slots {slots:?}"
            );
        }
    }
}

// A household whose shopper is reserved and held for its departure, as the restock queue
// leaves it before the departure event.
fn household_with_held_shopper() -> (
    HouseholdSystem,
    BuildingAllocator,
    AgentSystem,
    TransitNetwork,
    RegionGraph,
) {
    let mut household = make_household(0, 1, 30.0, 0.0);
    household.replenishment_state = REPLENISHMENT_NEEDS;
    let (mut households, mut allocator, mut agents, network, graph) =
        setup_replenishment_world(household, "held_res", "held_store", 50.0, 20.0);
    households.run_household_operational_hour(
        &mut agents,
        &mut allocator,
        &network,
        &graph,
        0,
        0.2,
    );
    assert_eq!(
        households.households[0].replenishment_state,
        REPLENISHMENT_SHOPPING_TO_STORE
    );
    assert!(
        agents.departure_held(0),
        "the shopper waits for its departure"
    );
    (households, allocator, agents, network, graph)
}

#[test]
fn an_eviction_before_the_departure_releases_the_shopper_and_refunds_the_purchase() {
    let (mut households, mut allocator, mut agents, _, _) = household_with_held_shopper();
    let supplies = household_supply_resource_runtime_id(&load_runtime_economy_catalog().unwrap());
    let reserved = households.households[0].reserved_total_cost;
    let budget = households.households[0].budget;
    let store_stock = allocator.buildings[1].inventory_units(supplies);
    // A household without an independent member is evicted at its review.
    households.households[0].adult_count = 0;
    households.resolve_household_housing(&mut agents, &mut allocator);
    let household = &households.households[0];
    assert_eq!(household.home_building_id, usize::MAX);
    assert_ne!(
        household.replenishment_state,
        REPLENISHMENT_SHOPPING_TO_STORE
    );
    assert_eq!(household.budget, budget + reserved);
    assert!(allocator.buildings[1].inventory_units(supplies) > store_stock);
    assert!(!agents.departure_held(0), "the shopper is free again");
}

#[test]
fn a_move_before_the_departure_cancels_the_unstarted_trip_and_refunds_it() {
    let (mut households, mut allocator, mut agents, network, graph) = household_with_held_shopper();
    let asset = register_test_asset(
        &mut allocator,
        "test",
        "held_new_home",
        ZoneClass::Residential,
    );
    allocator
        .buildings
        .push(make_building(-40.0, ZoneType::Residential, &asset, 0.0));
    allocator.rebuild_zone_index();
    allocator.rebuild_entrance_cache(&graph, &network.lane_system);
    let reserved = households.households[0].reserved_total_cost;
    let budget = households.households[0].budget;
    // The home breaks, and the household's review moves it to the new home.
    allocator.buildings[0].broken = true;
    households.resolve_household_housing(&mut agents, &mut allocator);
    let household = &households.households[0];
    assert_eq!(household.home_building_id, 2);
    assert_ne!(
        household.replenishment_state,
        REPLENISHMENT_SHOPPING_TO_STORE
    );
    assert_eq!(household.budget, budget + reserved);
    assert_eq!(agents.home_building[0], 2);
    assert!(!agents.departure_held(0), "the shopper is free again");
}

// `ECON-37`: the household waits for its car exactly when the supplies are home sooner by it.
#[test]
fn a_household_waits_for_its_car_only_when_the_supplies_are_home_sooner() {
    use crate::simulation::economy::households::replenishment::{
        CAR_NO_BAY, CAR_NO_STORE, CAR_WAITS, CAR_WALKS, car_wait_outcome,
    };
    // 600 s of waiting and 300 s by car beat 900 s on foot: 1,200 < 1,800 s.
    assert_eq!(car_wait_outcome(600.0, Some(900.0), || Ok(300.0)), CAR_WAITS);
    // Equal times walk: the comparison is strict.
    assert_eq!(car_wait_outcome(600.0, Some(900.0), || Ok(600.0)), CAR_WALKS);
    // A wait as long as the round trip on foot walks without timing the car.
    let untimed = || -> Result<f32, usize> { panic!("the car was timed") };
    assert_eq!(car_wait_outcome(1_800.0, Some(900.0), untimed), CAR_WALKS);
    // No store on foot is an endless walk: any timed car wins.
    assert_eq!(car_wait_outcome(30_000.0, Some(f32::INFINITY), || Ok(300.0)), CAR_WAITS);
    // An untimed walk walks, as today; so does a car with no bay at home or no store.
    assert_eq!(car_wait_outcome(600.0, None, untimed), CAR_WALKS);
    assert_eq!(car_wait_outcome(600.0, Some(900.0), || Err(CAR_NO_BAY)), CAR_NO_BAY);
    assert_eq!(car_wait_outcome(600.0, Some(900.0), || Err(CAR_NO_STORE)), CAR_NO_STORE);
}

// A household whose shopper (agent 0) is at home while the other member, `driver`, has the car
// on shift at the store's building `store_x` metres down the road.
struct CarAwayWorld {
    households: HouseholdSystem,
    allocator: BuildingAllocator,
    agents: AgentSystem,
    network: TransitNetwork,
    graph: RegionGraph,
    parking: crate::simulation::parking::ParkingSystem,
    car: Handle<crate::simulation::parking::Vehicle>,
    driver: usize,
    home_bay: Handle<crate::simulation::parking::Place>,
    // An hour of the driver's shift, at the household's check offset.
    hour: u32,
}

fn car_away_world(store_x: f32) -> CarAwayWorld {
    car_away_world_at(store_x, None)
}

// `car_away_world` with the driver at work in a third building at `work_x`, or at the store.
fn car_away_world_at(store_x: f32, work_x: Option<f32>) -> CarAwayWorld {
    use crate::simulation::economy::agents::tick::{ResidentMobility, car_return_minutes};
    let mut household = make_household(0, 2, 30.0, 2.0);
    household.replenishment_state = REPLENISHMENT_NEEDS;
    let (mut households, mut allocator, mut agents, network, graph) =
        setup_replenishment_world(household, "car_wait_res", "car_wait_store", 50.0, store_x);
    let work = if let Some(work_x) = work_x {
        let asset = register_test_asset(&mut allocator, "test", "car_wait_work", ZoneClass::Commercial);
        allocator.buildings.push(make_building(work_x, ZoneType::Commercial, &asset, 0.0));
        allocator.rebuild_zone_index();
        allocator.rebuild_entrance_cache(&graph, &network.lane_system);
        2
    } else {
        1
    };
    let driver = agents.spawn_housed_agent(0, 0.0, 0.0);
    agents.assign_household_id(driver, 0);

    let mut parking = door_bays(&mut allocator, &network, &graph);
    let home = allocator.building_handles.handle(0).to_bits();
    let car = parking.assign_household(0, crate::simulation::zoning::profiles::ZoneDensity::Low, [0.0, 0.0]);
    parking.park_new_car(car, home);
    parking.seed_fixture_car(car, home);
    let home_bay = parking.vehicle_place(car).unwrap();
    for member in [0, driver] {
        agents.parking_trip[member].vehicle = car;
    }
    // The driver took the car to work and is on shift there.
    let work_bay = parking
        .first_free_candidate(allocator.building_handles.handle(work).to_bits())
        .unwrap()
        .place;
    drive_car(&mut parking, car, agents.agent_handle(driver), work_bay);
    agents.current_building[driver] = work;
    agents.activity[driver] = ACTIVITY_WORK;
    agents.work_building[driver] = work;
    agents.schedule_seed[driver] = 7;
    agents.cached_commute_minutes[driver] = 20;
    agents.cached_schedule_work_building[driver] = work;
    agents.cached_work_profile_index[driver] = 0;
    assert!(ResidentMobility::for_agent(&parking, &agents, 0).car_away());

    let tuning = load_runtime_economy_tuning().unwrap();
    let catalog = load_runtime_economy_catalog().unwrap();
    let hour = (0..24u32)
        .find(|h| {
            let minute = (h * 60) as u16;
            car_return_minutes(&agents, &parking, car, &allocator, &tuning.operational_clock, &catalog, minute)
                .is_ok_and(|wait| wait > 60)
        })
        .expect("an hour of the shift");
    households.households[0].replenishment_offset_hours = hour as u16;
    CarAwayWorld { households, allocator, agents, network, graph, parking, car, driver, home_bay, hour }
}

// Household car `car` driven by `driver` to the free bay `bay` and left there, still borrowed.
pub(super) fn drive_car(
    parking: &mut crate::simulation::parking::ParkingSystem,
    car: Handle<crate::simulation::parking::Vehicle>,
    driver: AgentHandle,
    bay: Handle<crate::simulation::parking::Place>,
) {
    assert!(parking.reserve_trip(car, driver, bay));
    parking.set_moving(car, true);
    parking.release(car);
    assert!(parking.occupy(car, bay));
    parking.set_moving(car, false);
}

impl CarAwayWorld {
    fn bring_car_home(&mut self) {
        let driver = self.agents.agent_handle(self.driver);
        drive_car(&mut self.parking, self.car, driver, self.home_bay);
        self.parking.finish_outing(self.car, driver);
    }

    fn take_car_to_work(&mut self) {
        let work = self.allocator.building_handles.handle(1).to_bits();
        let bay = self.parking.first_free_candidate(work).unwrap().place;
        drive_car(&mut self.parking, self.car, self.agents.agent_handle(self.driver), bay);
    }

    fn slot(&self) -> u64 {
        u64::from(self.hour) * crate::simulation::core::scheduler::SLOTS_PER_HOUR
    }

    // The world's hour of restocks with the shoppers left held, as before their departures.
    fn dispatch(&mut self) {
        let slot = self.slot();
        self.households.queue_every_household_for_test(slot, &mut self.agents, &self.allocator);
        self.households.serve_restock_requests(
            slot, usize::MAX, &mut self.agents, &mut self.allocator, &self.network, &self.graph,
            0.2, Some(&self.parking),
        );
    }

    fn depart(&mut self) -> bool {
        self.depart_at(self.slot())
    }

    fn depart_at(&mut self, slot: u64) -> bool {
        self.households.release_shopper(
            slot, 0, &mut self.agents, &mut self.allocator, &self.network, &self.graph,
            Some(&self.parking),
        )
    }

    // What a reservation moves: the store's supplies, the household's cash, the day's spending
    // and failed trips, and the shopper's plan.
    fn books(&self) -> (f32, f32, f32, u32, usize, bool) {
        let supplies = household_supply_resource_runtime_id(&load_runtime_economy_catalog().unwrap());
        let ledger = self.households.daily_ledgers.first();
        (
            self.allocator.buildings[1].inventory_units(supplies),
            self.households.households[0].budget,
            ledger.map_or(0.0, |l| l.shopping_spend),
            ledger.map_or(0, |l| u32::from(l.shopper_trips_failed)),
            self.agents.planned_target_building[0],
            self.agents.departure_held(0),
        )
    }

    fn empty_store(&mut self) {
        let supplies = household_supply_resource_runtime_id(&load_runtime_economy_catalog().unwrap());
        let stock = self.allocator.buildings[1].inventory_units(supplies);
        self.allocator.buildings[1].remove_inventory_units(supplies, stock);
    }

    // The household's state, failure count and cooldown.
    fn state(&self) -> (u8, u16, u16) {
        let h = &self.households.households[0];
        (h.replenishment_state, h.replenishment_failure_count, h.cooldown_hours)
    }

    fn restock(&mut self, hour: u32) {
        self.households.run_household_replenishment_with_parking(
            &mut self.agents, &mut self.allocator, &self.network, &self.graph, hour, Some(&self.parking),
        );
    }

    // The unsaved counters of one car-away dispatch that ended in `outcome`.
    fn one_dispatch(outcome: usize) -> [u64; crate::simulation::economy::households::replenishment::CAR_WAIT_COUNTS] {
        let mut counts = [0; crate::simulation::economy::households::replenishment::CAR_WAIT_COUNTS];
        counts[0] = 1;
        counts[outcome] = 1;
        counts
    }
}

// `ECON-37`: `wait`, `drive` and `walk` are one unit, the clock seconds `TimeSystem` advances by.
#[test]
fn the_wait_the_drive_and_the_walk_are_all_clock_seconds() {
    use crate::simulation::core::time::{MINUTES_PER_DAY, TimeSystem};
    use crate::config::AGENT_WALK_SPEED_MS;
    use crate::simulation::economy::agents::tick::{ResidentMobility, car_return_minutes};
    use crate::simulation::economy::households::replenishment::car_away_wait_seconds;
    const STORE_X: f32 = 2_500.0;
    let world = car_away_world(STORE_X);
    let (agents, parking, allocator) = (&world.agents, &world.parking, &world.allocator);
    let mut clock = load_runtime_economy_tuning().unwrap().operational_clock.clone();
    let catalog = load_runtime_economy_catalog().unwrap();
    let minute = (world.hour * 60) as u16;
    let shopper = ResidentMobility::for_agent(parking, agents, 0);
    let pathfinds = std::sync::atomic::AtomicU32::new(0);
    let seconds = |mobility: &ResidentMobility<'_>| {
        f32::from(
            mobility
                .seconds(0, 1, allocator, &world.network, &world.graph, &pathfinds)
                .expect("a trip to the store"),
        )
    };

    // The trips: 2.5 km at walking speed, and far quicker by the car assumed at home.
    let walk = seconds(&shopper);
    let line = STORE_X / AGENT_WALK_SPEED_MS;
    assert!(walk >= line * 0.95 && walk <= line * 1.1, "walk {walk} s, line {line} s");
    let drive = seconds(&ResidentMobility::assumed_at_home(parking, agents, 0, 0, allocator).unwrap());
    assert!(drive > STORE_X / 40.0 && drive < walk / 2.0, "drive {drive} s, walk {walk} s");

    // The wait: a clock run on by that many seconds stands at the driver's return, whatever the
    // length of the day; the trips do not depend on it.
    let due = car_return_minutes(agents, parking, world.car, allocator, &clock, &catalog, minute).unwrap();
    for seconds_per_day in [clock.seconds_per_day, 2_880.0, 86_400.0] {
        clock.seconds_per_day = seconds_per_day;
        let wait = car_away_wait_seconds(
            Some(shopper), agents, allocator, &clock, &catalog, minute, &mut Default::default(),
        )
        .expect("a return estimate");
        let mut time = TimeSystem::new();
        time.seconds_per_day = seconds_per_day;
        time.speed_multiplier = 1.0;
        time.minute_of_day = minute;
        time.time_elapsed = 0.0;
        // Half a minute more, so rounding cannot leave the clock short of the minute.
        time.process_delta(f64::from(wait) + 0.5 * time.seconds_per_minute());
        assert_eq!(u32::from(time.minute_of_day), (u32::from(minute) + due) % u32::from(MINUTES_PER_DAY));
    }
}

// `ECON-37` at the dispatch: the store is 2.5 km away. The household waits, reserving nothing
// and counting no failure; once the car is back the ordinary dispatch sends the shopper, who
// may now take the car.
#[test]
fn a_household_waits_for_its_car_at_the_dispatch_and_shops_once_it_is_back() {
    use crate::simulation::economy::agents::tick::ResidentMobility;
    use crate::simulation::economy::households::replenishment::CAR_WAITS;
    let mut world = car_away_world(2_500.0);
    let budget = world.households.households[0].budget;
    world.restock(world.hour);
    let h = &world.households.households[0];
    assert_eq!(h.replenishment_state, REPLENISHMENT_WAITING_FOR_SHOPPER);
    assert_eq!((h.budget, h.replenishment_failure_count, h.cooldown_hours), (budget, 0, 0));
    assert_eq!(h.reserved_store_building_id, usize::MAX);
    let counts = CarAwayWorld::one_dispatch(CAR_WAITS);
    assert_eq!(world.households.car_wait_work, counts);

    // The car is back home: the next hour's dispatch is the ordinary one, by car.
    world.bring_car_home();
    assert!(ResidentMobility::for_agent(&world.parking, &world.agents, 0).eligible);
    world.restock(world.hour + 1);
    let h = &world.households.households[0];
    assert_eq!(h.replenishment_state, REPLENISHMENT_SHOPPING_TO_STORE);
    assert_eq!(h.reserved_store_building_id, 1);
    assert_eq!(world.households.car_wait_work, counts, "no car-away dispatch");
}

// `ECON-37` at the dispatch: a store 100 m away is not worth the wait, so the shopper walks now.
#[test]
fn a_household_with_its_car_out_walks_to_a_near_store_at_once() {
    use crate::simulation::economy::households::replenishment::CAR_WALKS;
    let mut world = car_away_world(100.0);
    world.restock(world.hour);
    let h = &world.households.households[0];
    assert_eq!(h.replenishment_state, REPLENISHMENT_SHOPPING_TO_STORE);
    assert_eq!(h.reserved_store_building_id, 1);
    assert_eq!(world.households.car_wait_work, CarAwayWorld::one_dispatch(CAR_WALKS));
}

// `ECON-37`: waiting is not failing. A household waiting for its car that finds the stores sold
// out keeps waiting while it has supplies; one out of supplies, one that was not waiting, or one
// whose car has no return estimate, fails.
#[test]
fn a_household_waiting_for_its_car_keeps_waiting_while_no_store_sells() {
    let mut world = car_away_world(2_500.0);
    world.restock(world.hour);
    assert_eq!(world.state(), (REPLENISHMENT_WAITING_FOR_SHOPPER, 0, 0));
    world.empty_store();
    world.restock(world.hour + 1);
    assert_eq!(world.state(), (REPLENISHMENT_WAITING_FOR_SHOPPER, 0, 0));
    // The driver is out on another errand: no estimate, so the empty hour is a failure.
    world.agents.activity[world.driver] = ACTIVITY_SHOPPING;
    world.restock(world.hour + 1);
    assert_eq!(world.households.households[0].replenishment_failure_count, 1);

    let mut world = car_away_world(2_500.0);
    world.restock(world.hour);
    world.empty_store();
    let h = &mut world.households.households[0];
    (h.stock, h.stock_days) = (0.0, 0.0);
    world.restock(world.hour + 1);
    assert_eq!(world.households.households[0].replenishment_failure_count, 1, "out of supplies");

    let mut world = car_away_world(2_500.0);
    world.empty_store();
    world.restock(world.hour);
    assert_eq!(world.households.households[0].replenishment_failure_count, 1, "it was not waiting");
}

// `ECON-37` at the paced departure: another member took the car after the reservation. The
// reservation goes back whole and the household waits; no failure.
#[test]
fn a_car_gone_at_the_departure_returns_the_reservation_whole() {
    let mut world = car_away_world(2_500.0);
    world.bring_car_home();
    let before = world.books();
    world.dispatch();
    assert_eq!(world.state(), (REPLENISHMENT_SHOPPING_TO_STORE, 0, 0));
    assert_ne!(world.books(), before);
    world.take_car_to_work();
    assert!(!world.depart());
    assert_eq!(world.state(), (REPLENISHMENT_WAITING_FOR_SHOPPER, 0, 0));
    assert_eq!(world.books(), before);
    let h = &world.households.households[0];
    assert_eq!((h.reserved_store_building_id, h.reserved_amount, h.reserved_total_cost), (usize::MAX, 0.0, 0.0));
}

// `ECON-37` at the paced departure: the shopper leaves as it did when the wait does not win, the
// car has no return estimate, or the car is home; and a shopper that left is refunded as before.
#[test]
fn the_shopper_leaves_unless_waiting_for_the_car_is_quicker() {
    use crate::simulation::economy::agents::tick::{ResidentMobility, car_return_minutes};
    let held = |store_x| {
        let mut world = car_away_world(store_x);
        world.bring_car_home();
        world.dispatch();
        assert_eq!(world.state().0, REPLENISHMENT_SHOPPING_TO_STORE);
        world
    };

    // `wait + 2 x drive` against `2 x walk` to the second: equal leaves, one less waits.
    let clock = load_runtime_economy_tuning().unwrap().operational_clock.clone();
    let catalog = load_runtime_economy_catalog().unwrap();
    assert_eq!(clock.seconds_per_day, 1_440.0, "a minute is one clock second");
    for (less, waits) in [(0, false), (1, true)] {
        let mut world = held(700.0);
        world.take_car_to_work();
        let pathfinds = std::sync::atomic::AtomicU32::new(0);
        let seconds = |mobility: ResidentMobility<'_>| {
            u32::from(mobility.seconds(0, 1, &world.allocator, &world.network, &world.graph, &pathfinds).unwrap())
        };
        let walk = seconds(ResidentMobility::for_agent(&world.parking, &world.agents, 0));
        let drive = seconds(
            ResidentMobility::assumed_at_home(&world.parking, &world.agents, 0, 0, &world.allocator).unwrap(),
        );
        let wait_at = |world: &CarAwayWorld, hour: u32| {
            car_return_minutes(&world.agents, &world.parking, world.car, &world.allocator, &clock, &catalog,
                (hour * 60) as u16)
        };
        // In the shift's last hour the estimate moves with the driver's commute, minute for minute.
        let commute = u32::from(world.agents.cached_commute_minutes[world.driver]);
        world.hour = (0..24)
            .filter(|&hour| wait_at(&world, hour).is_ok_and(|wait| wait > commute))
            .min_by_key(|&hour| wait_at(&world, hour).unwrap())
            .unwrap();
        let wait = |world: &CarAwayWorld| wait_at(world, world.hour).unwrap();
        let target = 2 * walk - 2 * drive - less;
        world.agents.cached_commute_minutes[world.driver] = (commute + target - wait(&world)) as u16;
        assert_eq!(wait(&world), target);
        assert_eq!(world.depart(), !waits);
        assert!(!world.agents.departure_held(0));
    }

    // No return estimate: the driver is out on another errand.
    let mut world = held(2_500.0);
    world.take_car_to_work();
    world.agents.activity[world.driver] = ACTIVITY_SHOPPING;
    assert!(world.depart());
    // The car came home again before the departure.
    let mut world = held(2_500.0);
    world.take_car_to_work();
    world.bring_car_home();
    assert!(world.depart());
    // A shopper already released is not called back by a stale event.
    world.take_car_to_work();
    assert!(world.depart());
    assert_eq!(world.state(), (REPLENISHMENT_SHOPPING_TO_STORE, 0, 0));
    // The shopper left the household: refunded, and a failure as before.
    let mut world = held(2_500.0);
    world.take_car_to_work();
    let reserved = world.households.households[0].reserved_total_cost;
    let budget = world.households.households[0].budget;
    world.households.households[0].shopping_agent = AgentHandle::NONE;
    assert!(!world.depart());
    let h = &world.households.households[0];
    assert_eq!((h.budget, h.replenishment_failure_count), (budget + reserved, 1));
}

// `car_away_world_at` in the last hour of the driver's shift. With `someone_home` the first
// member is free at home; else out on another errand, and only the driver could shop.
fn worker_world(store_x: f32, work_x: Option<f32>, someone_home: bool) -> CarAwayWorld {
    use crate::simulation::economy::agents::tick::agent_shift_end_minutes;
    let mut world = car_away_world_at(store_x, work_x);
    let tuning = load_runtime_economy_tuning().unwrap();
    let catalog = load_runtime_economy_catalog().unwrap();
    world.hour = (0..24)
        .find(|&hour| {
            agent_shift_end_minutes(
                &world.agents, world.driver, &world.allocator, &tuning.operational_clock, &catalog,
                (hour * 60) as u16,
            )
            .is_some_and(|left| left <= 60)
        })
        .expect("the shift's last hour");
    world.households.households[0].replenishment_offset_hours = world.hour as u16;
    if !someone_home {
        world.agents.activity[0] = ACTIVITY_SHOPPING;
    }
    world
}

impl CarAwayWorld {
    // The slot the reserved worker leaves at.
    fn worker_slot(&self) -> u64 {
        let household = self.households.handles.handle(0);
        self.households
            .worker_departure_slot(self.slot(), household, &self.agents, &self.allocator)
            .expect("a shopper held at work")
    }

    fn check(&mut self) {
        self.households.check_shopping_trip(
            0, &mut self.agents, &mut self.allocator, &self.network, &self.graph, 0.2,
            Some(&self.parking),
        );
    }

    fn worker_count(&self, count: usize) -> u64 {
        self.households.worker_trip_work.0[count]
    }

    // The driver is the reserved shopper and still works.
    fn assert_worker_held(&self) {
        let h = &self.households.households[0];
        assert_eq!(h.replenishment_state, REPLENISHMENT_SHOPPING_TO_STORE);
        assert_eq!(self.agents.resolve_agent(h.shopping_agent), Some(self.driver));
        assert!(self.agents.held_at_work(self.driver));
        assert_eq!(self.agents.planned_target_building[self.driver], h.reserved_store_building_id);
        assert_eq!(self.households.shops_from_work(0, &self.agents), Some(true));
    }

    // The driver is at work as if it had never been asked.
    fn assert_worker_works_on(&self) {
        let (a, driver) = (&self.agents, self.driver);
        assert!(!a.departure_held(driver));
        assert_eq!(a.activity[driver], ACTIVITY_WORK);
        assert_eq!(a.current_building[driver], a.work_building[driver]);
        assert_eq!((a.planned_target_building[driver], a.target_building[driver]), (usize::MAX, usize::MAX));
    }
}

// Indices of `WorkerTripCounts` read by several tests.
use super::super::worker_shopping::{
    WORKER_CAR_LEFT, WORKER_LEFT, WORKER_LEFT_EARLY, WORKER_NO_ONE_HOME, WORKER_NO_STORE,
    WORKER_RESERVED,
};

// `ECON-38`: a restock that would wait, for a shopper or for the car, goes to the member whose
// shift ends within the hour, at the store itself or elsewhere. It works on, leaves at its shift
// end, picks up and delivers; a car left behind would be counted.
#[test]
fn a_restock_that_would_wait_goes_to_the_member_whose_shift_ends_within_the_hour() {
    use super::super::worker_shopping::WORKER_CAR_WAIT;
    for (someone_home, work_x, car_home) in [
        (false, Some(1_500.0), true),
        (true, Some(1_500.0), true),
        (false, None, true),
        (true, None, false),
    ] {
        let mut world = worker_world(2_500.0, work_x, someone_home);
        let budget = world.households.households[0].budget;
        world.dispatch();
        world.assert_worker_held();
        assert!(world.households.households[0].budget < budget);
        let cause = if someone_home { WORKER_CAR_WAIT } else { WORKER_NO_ONE_HOME };
        assert_eq!((world.worker_count(cause), world.worker_count(WORKER_RESERVED)), (1, 1));
        // A second dispatch asks no one else, and the pickup waits for the departure.
        world.dispatch();
        world.check();
        world.assert_worker_held();
        assert_eq!(world.worker_count(WORKER_RESERVED), 1);

        let slot = world.worker_slot();
        assert!(slot > world.slot() && slot <= world.slot() + 61 * 16);
        assert!(world.depart_at(slot));
        assert_eq!((world.worker_count(WORKER_LEFT), world.worker_count(WORKER_LEFT_EARLY)), (1, 0));
        assert!(!world.agents.departure_held(world.driver));
        assert_eq!(world.households.shops_from_work(0, &world.agents), Some(true));

        arrive_agent_at_building(&mut world.agents, world.driver, 1, ACTIVITY_SHOPPING);
        world.check();
        assert_eq!(world.state().0, REPLENISHMENT_SHOPPING_RETURNING);
        assert_eq!(world.agents.planned_target_building[world.driver], 0);
        if car_home {
            world.bring_car_home();
        }
        arrive_agent_at_building(&mut world.agents, world.driver, 0, ACTIVITY_SHOPPING);
        world.check();
        assert_eq!(world.state().0, REPLENISHMENT_FULFILLED);
        assert_eq!(world.agents.activity[world.driver], ACTIVITY_HOME);
        assert_eq!(world.worker_count(WORKER_CAR_LEFT), u64::from(!car_home));
    }
    // A departure before the shift end is counted.
    let mut world = worker_world(2_500.0, Some(1_500.0), false);
    world.dispatch();
    let slot = world.worker_slot();
    assert!(world.depart_at(slot - 1));
    assert_eq!(world.worker_count(WORKER_LEFT_EARLY), 1);
}

// `ECON-38`: a member free at home goes at once, as before, whoever is at work.
#[test]
fn a_member_free_at_home_still_goes_before_the_member_at_work() {
    let mut world = worker_world(100.0, Some(300.0), true);
    world.dispatch();
    let h = &world.households.households[0];
    assert_eq!(h.replenishment_state, REPLENISHMENT_SHOPPING_TO_STORE);
    assert_eq!(h.shopping_agent, world.agents.agent_handle(0));
    assert_eq!(world.households.shops_from_work(0, &world.agents), Some(false));
    world.assert_worker_works_on();
    assert_eq!(world.households.worker_trip_work, Default::default());
}

// `ECON-38`: of two members at work the first in agent order shops, once.
#[test]
fn two_members_at_work_make_one_trip() {
    let mut world = worker_world(2_500.0, Some(1_500.0), false);
    let second = world.agents.spawn_housed_agent(0, 0.0, 0.0);
    world.agents.assign_household_id(second, 0);
    let (a, driver) = (&mut world.agents, world.driver);
    a.current_building[second] = 2;
    a.work_building[second] = 2;
    a.activity[second] = ACTIVITY_WORK;
    a.schedule_seed[second] = a.schedule_seed[driver];
    a.cached_commute_minutes[second] = 20;
    a.cached_schedule_work_building[second] = 2;
    a.cached_work_profile_index[second] = 0;
    world.dispatch();
    world.dispatch();
    world.assert_worker_held();
    assert_eq!(world.agents.planned_target_building[second], usize::MAX);
    assert_eq!(world.worker_count(WORKER_RESERVED), 1);
}

// `ECON-38`: with no store on the way home the household waits as without a worker, and no
// failure is counted.
#[test]
fn a_worker_with_no_store_on_its_way_leaves_the_household_waiting() {
    let mut world = worker_world(2_500.0, Some(1_500.0), false);
    world.empty_store();
    world.dispatch();
    assert_eq!(world.state(), (REPLENISHMENT_WAITING_FOR_SHOPPER, 0, 0));
    world.assert_worker_works_on();
    assert_eq!((world.worker_count(WORKER_NO_ONE_HOME), world.worker_count(WORKER_NO_STORE)), (1, 1));
}

// `ECON-38`: a purchase cancelled while its worker is held is refunded, and the worker works on
// to its shift end: the store stops selling, or is removed, or the household is evicted.
#[test]
fn a_worker_held_for_a_cancelled_purchase_works_on() {
    for case in 0..4 {
        let mut world = worker_world(2_500.0, Some(1_500.0), false);
        let budget = world.households.households[0].budget;
        world.dispatch();
        world.assert_worker_held();
        match case {
            0 => {
                world.allocator.buildings[1].broken = true;
                let phase = [world.households.handles.handle(0)];
                world.households.run_household_phase(&phase, &mut world.agents, &mut world.allocator);
            }
            1 => {
                world.agents.evacuate_building_for_removal(
                    1, &mut world.households, &mut world.allocator, &world.network, &world.graph,
                    1,
                );
                world.households.invalidate_building(1, &mut world.allocator);
            }
            2 => {
                world.agents.evict_building(1);
                world.households.invalidate_building(1, &mut world.allocator);
            }
            _ => {
                world.households.households[0].adult_count = 0;
                world.households.resolve_household_housing(&mut world.agents, &mut world.allocator);
                assert_eq!(world.households.households[0].home_building_id, usize::MAX);
            }
        }
        assert_ne!(world.state().0, REPLENISHMENT_SHOPPING_TO_STORE, "case {case}");
        assert!(world.households.households[0].budget > budget - 1.0e-3 || case == 0, "case {case}");
        world.assert_worker_works_on();
        // The departure event that is still pending finds nothing to do.
        assert!(!world.depart_at(world.slot() + 16 * 60));
        world.assert_worker_works_on();
    }
}

// `ECON-38`: a store that closes once the worker left ends the trip as any other's.
#[test]
fn a_worker_on_its_way_to_a_closed_store_goes_home() {
    let mut world = worker_world(2_500.0, Some(1_500.0), false);
    world.dispatch();
    let slot = world.worker_slot();
    assert!(world.depart_at(slot));
    world.allocator.buildings[1].broken = true;
    arrive_agent_at_building(&mut world.agents, world.driver, 1, ACTIVITY_SHOPPING);
    world.check();
    assert_eq!(world.households.households[0].replenishment_failure_count, 1);
    assert_eq!(world.agents.planned_target_building[world.driver], 0);
}

// `ECON-38`: the trip outlives the job and the home it was planned from, also when the store is
// the workplace the worker loses.
#[test]
fn a_held_worker_shops_on_after_losing_its_job_or_moving_home() {
    for work_x in [None, Some(1_500.0)] {
        let mut world = worker_world(2_500.0, work_x, false);
        world.dispatch();
        let slot = world.worker_slot();
        world.agents.assign_work_building(world.driver, usize::MAX, 0);
        world.assert_worker_held();
        assert!(world.depart_at(slot));
        assert_eq!(world.worker_count(WORKER_LEFT_EARLY), 0);
        assert_eq!(world.agents.planned_target_building[world.driver], 1);
    }

    let mut world = worker_world(2_500.0, Some(1_500.0), false);
    let asset = register_test_asset(&mut world.allocator, "test", "worker_new_home", ZoneClass::Residential);
    world.allocator.buildings.push(make_building(-40.0, ZoneType::Residential, &asset, 0.0));
    world.allocator.rebuild_zone_index();
    world.allocator.rebuild_entrance_cache(&world.graph, &world.network.lane_system);
    world.dispatch();
    world.allocator.buildings[0].broken = true;
    world.households.resolve_household_housing(&mut world.agents, &mut world.allocator);
    assert_eq!(world.households.households[0].home_building_id, 3);
    world.assert_worker_held();
    let slot = world.worker_slot();
    assert!(world.depart_at(slot));
    arrive_agent_at_building(&mut world.agents, world.driver, 1, ACTIVITY_SHOPPING);
    world.check();
    assert_eq!(world.agents.planned_target_building[world.driver], 3);
}

// `ECON-69`: a worker held to shop on its way home who retires shops on without its job, and its
// death waits for the delivery.
#[test]
fn a_held_worker_shops_on_after_retiring_and_dies_after_the_delivery() {
    use crate::simulation::economy::agents::ages::death_age;
    let mut world = worker_world(2_500.0, Some(1_500.0), false);
    let (catalog, day) = (load_runtime_economy_catalog().unwrap(), 200);
    let driver = world.driver;
    world.dispatch();
    let slot = world.worker_slot();
    let work = world.agents.work_building[driver];
    let workers = world.allocator.buildings[work].worker_count;
    let age = |world: &mut CarAwayWorld, years: i32| {
        world.agents.birth_day[driver] = day as i32 - years;
        world.households.age_resident(
            driver, day, &mut world.agents, &mut world.allocator, &catalog,
        );
    };
    age(&mut world, 65);
    assert_eq!(world.agents.work_building[driver], usize::MAX);
    assert_eq!(world.allocator.buildings[work].worker_count, workers.saturating_sub(1));
    world.assert_worker_held();
    let end = death_age(world.agents.schedule_seed[driver]);
    age(&mut world, end);
    let waits = |world: &mut CarAwayWorld, when: &str| {
        let died = world.households.serve_deaths(
            2, day, &mut world.agents, &mut world.allocator, &world.parking,
        );
        assert_eq!((died, world.households.deaths.len()), (0, 1), "{when}");
    };
    waits(&mut world, "held for the trip");
    assert!(world.depart_at(slot));
    waits(&mut world, "on its way");
    arrive_agent_at_building(&mut world.agents, driver, 1, ACTIVITY_SHOPPING);
    world.check();
    assert_eq!(world.agents.planned_target_building[driver], 0);
    waits(&mut world, "with the goods");
    // The way home gives the car back, as an arrival does in the tick.
    world.bring_car_home();
    arrive_agent_at_building(&mut world.agents, driver, 0, ACTIVITY_SHOPPING);
    world.check();
    assert_eq!(world.households.households[0].replenishment_state, REPLENISHMENT_FULFILLED);
    let died = world.households.serve_deaths(
        2, day, &mut world.agents, &mut world.allocator, &world.parking,
    );
    assert_eq!((died, world.households.deaths.len()), (1, 0));
    assert_eq!(world.households.households[0].member_count, 1, "the other member stays");
}

// `ECON-38`: the comparison at the departure (`ECON-50`) is a home shopper's. A worker leaves
// although the car is out with another member and waiting for it would be quicker.
#[test]
fn a_worker_leaves_whatever_the_car_does() {
    // The worker has a shift of its own that ends within the hour, the driver's ends later.
    let world_with = |hour: u32, seed: u32| {
        let mut world = car_away_world_at(2_500.0, Some(1_500.0));
        let second = world.agents.spawn_housed_agent(0, 0.0, 0.0);
        world.agents.assign_household_id(second, 0);
        let a = &mut world.agents;
        a.parking_trip[second].vehicle = world.car;
        a.current_building[second] = 2;
        a.work_building[second] = 2;
        a.activity[second] = ACTIVITY_WORK;
        a.schedule_seed[second] = seed;
        a.cached_commute_minutes[second] = 20;
        a.cached_schedule_work_building[second] = 2;
        a.cached_work_profile_index[second] = 1;
        world.hour = hour;
        world.households.households[0].replenishment_offset_hours = hour as u16;
        world.dispatch();
        let h = &world.households.households[0];
        let picked = world.agents.resolve_agent(h.shopping_agent) == Some(second);
        world.driver = second;
        picked.then_some(world)
    };
    let mut world = (0..24)
        .flat_map(|hour| (0..40).map(move |seed| (hour, seed)))
        .find_map(|(hour, seed)| world_with(hour, seed))
        .expect("a shift that ends in the driver's");
    world.assert_worker_held();
    assert!(
        crate::simulation::economy::agents::tick::ResidentMobility::for_agent(
            &world.parking, &world.agents, world.driver,
        )
        .car_away()
    );
    let slot = world.worker_slot();
    assert!(world.depart_at(slot));
    assert_eq!(world.state().0, REPLENISHMENT_SHOPPING_TO_STORE);
}

// `ECON-38` through the agent tick, with and without parking, by car and on foot, and at the
// worker's own workplace: it works on until the very slot the scheduler sends a colleague of the
// same shift home at, then goes to the store and home.
#[test]
fn a_worker_leaves_with_its_shift_and_brings_the_supplies_home() {
    use crate::simulation::core::time::TimeSystem;
    for (parked, drives, work_x) in [
        (true, true, Some(1_200.0)),
        (true, false, Some(1_200.0)),
        (true, true, None),
        (false, false, Some(1_200.0)),
    ] {
        let mut world = worker_world(1_500.0, work_x, false);
        let (driver, work) = (world.driver, world.agents.work_building[world.driver]);
        let colleague = world.agents.spawn_housed_agent(0, 0.0, 0.0);
        let a = &mut world.agents;
        // Only the household's own car drives.
        a.has_car[driver] = false;
        a.has_car[colleague] = false;
        a.current_building[colleague] = work;
        a.work_building[colleague] = work;
        a.activity[colleague] = ACTIVITY_WORK;
        a.schedule_seed[colleague] = a.schedule_seed[driver];
        a.cached_commute_minutes[colleague] = 20;
        a.cached_schedule_work_building[colleague] = work;
        a.cached_work_profile_index[colleague] = 0;
        if !parked || !drives {
            // Its household has no car.
            a.parking_trip[driver].vehicle = Handle::NONE;
            a.parking_trip[0].vehicle = Handle::NONE;
        }
        let stock = world.households.households[0].stock;
        let slot = world.slot();
        world.households.queue_every_household_for_test(slot, &mut world.agents, &world.allocator);
        world.households.serve_restock_requests(
            slot, usize::MAX, &mut world.agents, &mut world.allocator, &world.network, &world.graph,
            0.2, parked.then_some(&world.parking),
        );
        world.assert_worker_held();
        let leaves = world.worker_slot();
        let mut time = TimeSystem::new();
        let (mut drove, mut done) = (false, false);
        // Every slot around the departure, then on until the supplies are home.
        for slot in (slot..slot + 4).chain(leaves - 4..leaves + 400 * 16) {
            time.minute_of_day = ((slot / 16) % 1_440) as u16;
            time.time_elapsed = ((slot % 16) as f64 + 0.5) / 16.0 * time.seconds_per_minute();
            if slot == leaves {
                assert!(world.depart_at(slot));
            }
            for _ in 0..8 {
                let (agents, network, graph) = (&mut world.agents, &mut world.network, &mut world.graph);
                if parked {
                    agents.tick_with_parking(&world.allocator, network, graph, 0.5, &time, &mut world.parking);
                } else {
                    agents.tick(&world.allocator, network, graph, 0.5, &time);
                }
                drove |= world.agents.transit_mode[driver] == crate::simulation::economy::agents::MODE_CAR
                    && world.agents.transit[driver] != TRANSIT_IN_BUILDING;
            }
            if slot < leaves {
                world.assert_worker_held();
                assert_eq!(world.agents.current_building[colleague], work, "slot {slot} of {leaves}");
                assert_eq!(world.agents.planned_target_building[colleague], usize::MAX);
            } else if slot == leaves {
                assert_ne!(
                    (world.agents.current_building[colleague], world.agents.planned_target_building[colleague]),
                    (work, usize::MAX),
                    "the colleague leaves in the same slot",
                );
            }
            for arrived in std::mem::take(&mut world.agents.trip_arrivals) {
                let agent = world.agents.resolve_agent(arrived).unwrap();
                if agent == driver && world.households.shopper_arrived(0, agent, &world.agents) {
                    world.check();
                }
            }
            done = world.state().0 == REPLENISHMENT_FULFILLED;
            if done {
                break;
            }
        }
        assert!(done, "parked {parked} drives {drives} work {work_x:?}: {:?}", world.state());
        assert_eq!(drove, drives);
        assert!(world.households.households[0].stock > stock);
        assert_eq!(world.agents.current_building[driver], 0);
        assert_eq!(world.agents.activity[driver], ACTIVITY_HOME);
        assert_eq!((world.worker_count(WORKER_LEFT_EARLY), world.worker_count(WORKER_CAR_LEFT)), (0, 0));
        assert_eq!(world.parking.borrowed_by(world.car).is_some(), !drives);
    }
}
