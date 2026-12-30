// SPDX-License-Identifier: GPL-3.0-or-later

//! Representative service visit tests.

use super::support::*;
use super::*;
use crate::simulation::economy::agents::{ACTIVITY_HOME, ACTIVITY_SHOPPING};

#[test]
fn personal_service_demand_schedules_visible_barber_visit() {
    let catalog = load_runtime_economy_catalog().expect("runtime economy catalog");
    let personal_service_profile = catalog
        .profile_for_id("personal_service_small")
        .expect("personal service profile");
    let mut allocator = BuildingAllocator::new();
    let residential_asset = register_test_asset(
        &mut allocator,
        "test",
        "service_visit_home",
        ZoneClass::Residential,
    );
    let barber_asset = register_test_commercial_asset_with_profile(
        &mut allocator,
        "test",
        "service_visit_barber",
        "personal_service_small",
    );
    allocator.buildings.push(make_building(
        0.0,
        ZoneType::Residential,
        &residential_asset,
        0.0,
    ));
    let mut barber = make_building(30.0, ZoneType::Commercial, &barber_asset, 0.0);
    barber.economy_profile_runtime_id = personal_service_profile.runtime_id;
    barber.worker_count = 1;
    barber.commercial_activity_floor_scale = 1.0;
    allocator.buildings.push(barber);
    let (mut graph, mut network) = simple_work_graph();
    allocator.rebuild_zone_index();
    allocator.rebuild_entrance_cache(&graph, &network.lane_system);

    let mut households = HouseholdSystem::new();
    households
        .households
        .push(make_household(0, 1000, 10.0, 10.0));
    let mut agents = AgentSystem::new();
    let visitor = agents.spawn_housed_agent(0, 0.0, 0.0);
    agents.assign_household_id(visitor, 0);

    households.run_visible_service_visits_for_test(
        &mut agents,
        &mut allocator,
        &network,
        &graph,
        0,
    );

    assert_eq!(agents.planned_target_building[visitor], 1);
    assert_eq!(agents.planned_activity[visitor], ACTIVITY_SHOPPING);

    let tuning = load_runtime_economy_tuning().unwrap();
    let policy = crate::simulation::economy::fiscal::CityFiscalPolicy::from_runtime_tuning(&tuning);
    households.job_funding.customers.refresh(
        &households.households,
        &allocator,
        &catalog,
        &tuning,
        &policy,
        1_000_000.0,
        &network,
        &graph,
    );
    assert!(
        households
            .job_funding
            .customers
            .walking_proofs(&network)
            .is_some()
    );
    // Appending a building and publishing fresh entrances leave lane connectivity intact.
    // Unchanged home geometry remains reusable; changed or invalid entrances need fresh work.
    allocator.buildings.push(make_building(
        90.0,
        ZoneType::Residential,
        &residential_asset,
        0.0,
    ));
    allocator.rebuild_zone_index();
    allocator.rebuild_entrance_cache(&graph, &network.lane_system);
    for invalidate in [false, true] {
        if invalidate {
            network.cch_graph.metric_revision += 1;
        }
        assert_eq!(
            households
                .job_funding
                .customers
                .walking_proofs(&network)
                .is_none(),
            invalidate
        );
        for invalid_entrance in [false, true] {
            let entrance = allocator.entrances[0].clone();
            if invalid_entrance {
                allocator.entrances[0] = Default::default();
            }
            let cached = households
                .job_funding
                .customers
                .household_walking_access(0, 0, &allocator, &network);
            assert_eq!(cached.is_some(), !invalidate && !invalid_entrance);
            if let Some(cached) = cached {
                let walking = households
                    .job_funding
                    .customers
                    .walking_proofs(&network)
                    .unwrap();
                assert_eq!(
                    cached,
                    crate::simulation::economy::agents::tick::BuildingWalkingAccess::at_entrance(
                        &allocator.entrances[0],
                        &network,
                        &graph,
                        walking
                    )
                );
            }
            assert!(
                households
                    .job_funding
                    .customers
                    .household_walking_access(0, 2, &allocator, &network)
                    .is_none()
            );
            assert!(
                households
                    .job_funding
                    .customers
                    .household_walking_access(1, 0, &allocator, &network)
                    .is_none()
            );
            agents.planned_target_building[visitor] = usize::MAX;
            agents.planned_activity[visitor] = ACTIVITY_HOME;
            households.run_visible_service_visits_for_test(
                &mut agents,
                &mut allocator,
                &network,
                &graph,
                0,
            );
            assert_eq!(
                agents.planned_target_building[visitor],
                if invalid_entrance { usize::MAX } else { 1 }
            );
            assert_eq!(
                agents.planned_activity[visitor],
                if invalid_entrance {
                    ACTIVITY_HOME
                } else {
                    ACTIVITY_SHOPPING
                }
            );
            allocator.entrances[0] = entrance;
        }
    }
    households.job_funding.customers.refresh(
        &households.households,
        &allocator,
        &catalog,
        &tuning,
        &policy,
        1_000_000.0,
        &network,
        &graph,
    );
    assert!(
        households
            .job_funding
            .customers
            .walking_proofs(&network)
            .is_some()
    );
    // Terrain authoring may rebuild the same lane count without rebuilding CCH.
    let mut copied = crate::simulation::economy::customers::ConsumerMarket::default();
    copied.copy_reservations_from(&households.job_funding.customers);
    let count = network.lane_system.lanes.len();
    network.lane_system.rebuild(&mut graph);
    assert_eq!(network.lane_system.lanes.len(), count);
    assert!(
        households
            .job_funding
            .customers
            .walking_proofs(&network)
            .is_none()
    );
    households.job_funding.customers.refresh(
        &households.households,
        &allocator,
        &catalog,
        &tuning,
        &policy,
        1_000_000.0,
        &network,
        &graph,
    );
    copied.copy_reservations_from(&households.job_funding.customers);
    assert!(
        copied.walking_proofs(&network).is_some(),
        "construction forks follow the lane revision"
    );
}

#[test]
fn personal_service_visit_waits_when_household_needs_replenishment() {
    let catalog = load_runtime_economy_catalog().expect("runtime economy catalog");
    let personal_service_profile = catalog
        .profile_for_id("personal_service_small")
        .expect("personal service profile");
    let mut allocator = BuildingAllocator::new();
    let residential_asset = register_test_asset(
        &mut allocator,
        "test",
        "service_wait_home",
        ZoneClass::Residential,
    );
    let barber_asset = register_test_commercial_asset_with_profile(
        &mut allocator,
        "test",
        "service_wait_barber",
        "personal_service_small",
    );
    allocator.buildings.push(make_building(
        0.0,
        ZoneType::Residential,
        &residential_asset,
        0.0,
    ));
    let mut barber = make_building(30.0, ZoneType::Commercial, &barber_asset, 0.0);
    barber.economy_profile_runtime_id = personal_service_profile.runtime_id;
    barber.worker_count = 1;
    barber.commercial_activity_floor_scale = 1.0;
    allocator.buildings.push(barber);
    let (graph, network) = simple_work_graph();
    allocator.rebuild_zone_index();
    allocator.rebuild_entrance_cache(&graph, &network.lane_system);

    let mut households = HouseholdSystem::new();
    let mut household = make_household(0, 1000, 10.0, 0.5);
    household.replenishment_state = REPLENISHMENT_NEEDS;
    households.households.push(household);
    let mut agents = AgentSystem::new();
    let visitor = agents.spawn_housed_agent(0, 0.0, 0.0);
    agents.assign_household_id(visitor, 0);

    households.run_visible_service_visits_for_test(
        &mut agents,
        &mut allocator,
        &network,
        &graph,
        0,
    );

    assert_eq!(agents.planned_target_building[visitor], usize::MAX);
}

#[test]
fn health_essentials_service_does_not_spawn_pharmacy_visit_yet() {
    let catalog = load_runtime_economy_catalog().expect("runtime economy catalog");
    let health_profile = catalog
        .profile_for_id("health_essentials_small")
        .expect("health essentials profile");
    let mut allocator = BuildingAllocator::new();
    let residential_asset = register_test_asset(
        &mut allocator,
        "test",
        "pharmacy_visit_home",
        ZoneClass::Residential,
    );
    let pharmacy_asset = register_test_commercial_asset_with_profile(
        &mut allocator,
        "test",
        "pharmacy_visit_store",
        "health_essentials_small",
    );
    allocator.buildings.push(make_building(
        0.0,
        ZoneType::Residential,
        &residential_asset,
        0.0,
    ));
    let mut pharmacy = make_building(30.0, ZoneType::Commercial, &pharmacy_asset, 0.0);
    pharmacy.economy_profile_runtime_id = health_profile.runtime_id;
    pharmacy.worker_count = 1;
    pharmacy.commercial_activity_floor_scale = 1.0;
    allocator.buildings.push(pharmacy);
    let (graph, network) = simple_work_graph();
    allocator.rebuild_zone_index();
    allocator.rebuild_entrance_cache(&graph, &network.lane_system);

    let mut households = HouseholdSystem::new();
    households
        .households
        .push(make_household(0, 1000, 10.0, 10.0));
    let mut agents = AgentSystem::new();
    let visitor = agents.spawn_housed_agent(0, 0.0, 0.0);
    agents.assign_household_id(visitor, 0);

    households.run_visible_service_visits_for_test(
        &mut agents,
        &mut allocator,
        &network,
        &graph,
        0,
    );

    assert_eq!(agents.planned_target_building[visitor], usize::MAX);
}

#[test]
fn personal_service_visitor_returns_home_on_next_household_pass() {
    let catalog = load_runtime_economy_catalog().expect("runtime economy catalog");
    let personal_service_profile = catalog
        .profile_for_id("personal_service_small")
        .expect("personal service profile");
    let mut allocator = BuildingAllocator::new();
    let residential_asset = register_test_asset(
        &mut allocator,
        "test",
        "service_return_home",
        ZoneClass::Residential,
    );
    let barber_asset = register_test_commercial_asset_with_profile(
        &mut allocator,
        "test",
        "service_return_barber",
        "personal_service_small",
    );
    allocator.buildings.push(make_building(
        0.0,
        ZoneType::Residential,
        &residential_asset,
        0.0,
    ));
    let mut barber = make_building(30.0, ZoneType::Commercial, &barber_asset, 0.0);
    barber.economy_profile_runtime_id = personal_service_profile.runtime_id;
    barber.worker_count = 1;
    barber.commercial_activity_floor_scale = 1.0;
    allocator.buildings.push(barber);
    let (graph, network) = simple_work_graph();
    allocator.rebuild_zone_index();
    allocator.rebuild_entrance_cache(&graph, &network.lane_system);

    let mut households = HouseholdSystem::new();
    households.households.push(make_household(0, 2, 10.0, 10.0));
    let mut agents = AgentSystem::new();
    let visitor = agents.spawn_housed_agent(0, 0.0, 0.0);
    agents.assign_household_id(visitor, 0);
    arrive_agent_at_building(&mut agents, visitor, 1, ACTIVITY_SHOPPING);

    households.run_visible_service_visits_for_test(
        &mut agents,
        &mut allocator,
        &network,
        &graph,
        1,
    );

    assert_eq!(agents.planned_target_building[visitor], 0);
    assert_eq!(agents.planned_activity[visitor], ACTIVITY_HOME);
}

// `ECON-67`: 10,000 visits drawn by the homes of each level, on a catalog whose second visited
// service (`leisure`, 0.2 a resident a day beside 0.1) is bought from level 2 on.
#[test]
fn a_homes_level_and_the_rates_decide_which_service_its_visits_go_to() {
    use crate::simulation::core::scheduler::SLOTS_PER_HOUR;
    use crate::simulation::economy::definitions::{TestEconomy, stand_on_test_economy};
    const HOMES: usize = 1_000;
    const MEMBERS: u16 = 4;
    const VISITS: usize = 10_000;
    stand_on_test_economy(TestEconomy::LeisureTown);
    let catalog = load_runtime_economy_catalog().unwrap();
    let mut allocator = BuildingAllocator::new();
    let asset = register_test_asset(&mut allocator, "test", "draw_home", ZoneClass::Residential);
    let mut households = HouseholdSystem::new();
    for home in 0..HOMES {
        allocator
            .buildings
            .push(make_building(home as f32, ZoneType::Residential, &asset, 0.0));
        households
            .households
            .push(make_household(home, MEMBERS, 10.0, 10.0));
    }
    households.handles.register_appended(HOMES);
    for (level, rates) in [(1, [0.1, 0.0]), (2, [0.1, 0.2]), (3, [0.1, 0.2])] {
        for home in &mut allocator.buildings {
            home.level = level;
        }
        let mut visits = [0_usize; 2];
        let mut household_hours = 0_usize;
        'hours: for hour in 0.. {
            let slot = hour * SLOTS_PER_HOUR + 7;
            for household in 0..HOMES {
                household_hours += 1;
                households.request_service_visit(household, slot, &catalog, &allocator);
                let Some((queued, handle)) = households.visit_requests.pop() else {
                    continue;
                };
                assert_eq!((queued, households.handles.resolve(handle)), (slot, Some(household)));
                let service = super::super::service_visits::requested_service(
                    queued,
                    household,
                    &households.households[household],
                    &catalog,
                    &allocator,
                );
                visits[service.expect("a drawn visit has a service")] += 1;
                if visits.iter().sum::<usize>() == VISITS {
                    break 'hours;
                }
            }
        }
        let rate: f64 = rates.iter().sum();
        let near = |got: f64, expected: f64| (got - expected).abs() <= 0.05 * expected;
        let drawn = household_hours as f64 * f64::from(MEMBERS) * rate / 24.0;
        assert!(near(VISITS as f64, drawn), "level {level}: {drawn} visits expected");
        for (service, got) in visits.into_iter().enumerate() {
            let expected = VISITS as f64 * rates[service] / rate;
            assert!(near(got as f64, expected), "level {level}: {visits:?}");
        }
    }
}

// The same catalog on a street with a barber and a leisure shop: each visitor goes to the store
// of the service its household drew, only the level 2 home's to the leisure shop, and comes
// home from either. Without a leisure shop in the hour's front its visits are not queued.
#[test]
fn a_visitor_goes_to_a_store_of_the_service_its_household_drew() {
    use crate::simulation::core::scheduler::SLOTS_PER_HOUR;
    use crate::simulation::economy::definitions::{TestEconomy, stand_on_test_economy};
    stand_on_test_economy(TestEconomy::LeisureTown);
    let catalog = load_runtime_economy_catalog().unwrap();
    let mut allocator = BuildingAllocator::new();
    let home = register_test_asset(&mut allocator, "test", "street_home", ZoneClass::Residential);
    for (x, level) in [(0.0, 1), (10.0, 2)] {
        let mut building = make_building(x, ZoneType::Residential, &home, 0.0);
        building.level = level;
        allocator.buildings.push(building);
    }
    // Buildings 2 and 3 sell the visited services 0 and 1.
    for (x, profile) in [(30.0, "personal_service_small"), (60.0, "leisure_shop")] {
        let asset =
            register_test_commercial_asset_with_profile(&mut allocator, "test", profile, profile);
        let mut store = make_building(x, ZoneType::Commercial, &asset, 0.0);
        store.economy_profile_runtime_id = catalog.profile_for_id(profile).unwrap().runtime_id;
        store.worker_count = 1;
        store.commercial_activity_floor_scale = 1.0;
        allocator.buildings.push(store);
    }
    let (graph, network) = simple_work_graph();
    allocator.rebuild_zone_index();
    allocator.rebuild_entrance_cache(&graph, &network.lane_system);

    let mut households = HouseholdSystem::new();
    let mut agents = AgentSystem::new();
    for household in 0..2 {
        // Enough members to draw a visit every hour.
        households
            .households
            .push(make_household(household, 1_000, 10.0, 10.0));
        let visitor = agents.spawn_housed_agent(household, 0.0, 0.0);
        agents.assign_household_id(visitor, household);
    }
    let mut targets = [[0; 2]; 2];
    for hour in 0..48 {
        for agent in 0..2 {
            agents.planned_target_building[agent] = usize::MAX;
            agents.planned_activity[agent] = ACTIVITY_HOME;
        }
        households.run_visible_service_visits_for_test(
            &mut agents,
            &mut allocator,
            &network,
            &graph,
            hour,
        );
        for agent in 0..2 {
            let service = super::super::service_visits::requested_service(
                u64::from(hour) * SLOTS_PER_HOUR,
                agent,
                &households.households[agent],
                &catalog,
                &allocator,
            )
            .unwrap();
            assert_eq!(agents.planned_target_building[agent], 2 + service, "hour {hour}");
            targets[agent][service] += 1;
        }
    }
    assert_eq!(targets[0], [48, 0]);
    assert!(targets[1][0] > 0 && targets[1][1] > targets[1][0], "{targets:?}");
    // A front list per kind: no grocery, a barber, a leisure shop, no school.
    let (_, front) = households.destinations.saved().front.unwrap();
    assert_eq!(front.iter().map(Vec::len).collect::<Vec<_>>(), [0, 1, 1, 0]);

    // Either visit ends with the visitor's way home.
    for store in [2, 3] {
        arrive_agent_at_building(&mut agents, 1, store, ACTIVITY_SHOPPING);
        assert!(!households.end_service_visit(1, &mut agents, &allocator));
        assert_eq!(agents.planned_target_building[1], 1);
        assert_eq!(agents.planned_activity[1], ACTIVITY_HOME);
    }

    // The leisure shop closes: once the hour's front lacks it, only barber visits queue.
    allocator.buildings[3].broken = true;
    arrive_agent_at_building(&mut agents, 1, 1, ACTIVITY_HOME);
    let mut queued = [0; 2];
    for hour in 48..96_u32 {
        let slot = u64::from(hour) * SLOTS_PER_HOUR;
        let front =
            households.destination_front(slot, &mut allocator, &network, &graph, &catalog, None);
        households.destinations.restore_front(front);
        households.request_service_visit(1, slot, &catalog, &allocator);
        let service = super::super::service_visits::requested_service(
            slot,
            1,
            &households.households[1],
            &catalog,
            &allocator,
        )
        .unwrap();
        let taken = households.visit_requests.pop().is_some();
        assert_eq!(taken, service == 0, "hour {hour}");
        queued[service] += 1;
    }
    assert!(queued.iter().all(|&count| count > 0), "{queued:?}");
}

// Two homes, each next door to its store. In the same hour the level 2 home draws car
// services and the level 1 home draws the barber. Use the actual queue, holds and movement.
struct VisitStreet {
    households: HouseholdSystem,
    agents: AgentSystem,
    allocator: BuildingAllocator,
    network: TransitNetwork,
    graph: RegionGraph,
    parking: Option<crate::simulation::parking::ParkingSystem>,
}

impl VisitStreet {
    fn new(parked: bool) -> Self {
        let catalog = load_runtime_economy_catalog().unwrap();
        let mut allocator = BuildingAllocator::new();
        let home = register_test_asset(&mut allocator, "test", "home", ZoneClass::Residential);
        for (x, level) in [(0.0, 2), (100.0, 1)] {
            let mut building = make_building(x, ZoneType::Residential, &home, 0.0);
            building.level = level;
            allocator.buildings.push(building);
        }
        for (x, id) in [(20.0, "service_station"), (120.0, "personal_service_small")] {
            let asset = register_test_commercial_asset_with_profile(&mut allocator, "test", id, id);
            let mut shop = make_building(x, ZoneType::Commercial, &asset, 0.0);
            let profile = catalog.profile_for_id(id).unwrap();
            shop.economy_profile_runtime_id = profile.runtime_id;
            shop.worker_count = profile.worker_capacity;
            for input in &profile.inputs {
                shop.set_inventory_units(input.resource_runtime_id, input.units_per_day);
            }
            shop.commercial_activity_floor_scale = 1.0;
            allocator.buildings.push(shop);
        }
        let (graph, network) = simple_work_graph();
        allocator.rebuild_zone_index();
        allocator.rebuild_entrance_cache(&graph, &network.lane_system);
        let mut households = HouseholdSystem::new();
        let (mut agents, parking) = if parked {
            let (agents, mut parking, _) =
                crate::simulation::economy::households::tests::replenishment_fixtures::one_car_town(&mut allocator, &network, &graph, 0);
            // The bay fixture defers the publication that fills the car destination lists.
            households.destination_topology.refresh(&network, &graph);
            parking.refresh_economy_metadata(
                &allocator, &network, &graph, households.destination_topology.car(),
            );
            (agents, Some(parking))
        } else {
            let mut agents = AgentSystem::new();
            agents.spawn_housed_agent(0, 0.0, 0.0);
            (agents, None)
        };
        agents.has_car[0] = true;
        agents.spawn_housed_agent(1, 100.0, 0.0);
        agents.has_car[1] = false;
        for i in 0..2 {
            agents.assign_household_id(i, i);
            households.households.push(make_household(i, 1_000, 10.0, 10.0));
        }
        Self { households, agents, allocator, network, graph, parking }
    }

    fn serve(&mut self) {
        let catalog = load_runtime_economy_catalog().unwrap();
        let h = &mut self.households;
        let slot = (0..100)
            .map(|hour| hour * crate::simulation::core::scheduler::SLOTS_PER_HOUR)
            .find(|&slot| {
                super::super::service_visits::requested_service(
                    slot, 0, &h.households[0], &catalog, &self.allocator,
                ).is_some_and(|s| catalog.visited_services()[s].by_car)
            })
            .unwrap();
        h.queue_every_household_for_test(slot, &mut self.agents, &self.allocator);
        assert_eq!(h.serve_visits(
            slot, 2, &mut self.agents, &mut self.allocator, &self.network, &self.graph,
            self.parking.as_ref(),
        ), 2);
        assert!(h.visit_requests.is_empty());
        assert_eq!(self.agents.planned_target_building[1], 3);
    }

    fn take_car(&mut self) {
        let Some(parking) = &mut self.parking else {
            self.agents.has_car[0] = false;
            return;
        };
        let car = self.agents.parking_trip[0].vehicle;
        let other = self.agents.spawn_housed_agent(0, 0.0, 0.0);
        self.agents.assign_household_id(other, 0);
        self.agents.parking_trip[other].vehicle = car;
        arrive_agent_at_building(&mut self.agents, other, 3, crate::simulation::economy::agents::ACTIVITY_WORK);
        let door = self.allocator.building_handles.handle(3).to_bits();
        let bay = parking.first_free_candidate(door).unwrap().place;
        crate::simulation::economy::households::tests::replenishment_fixtures::drive_car(parking, car, self.agents.agent_handle(other), bay);
    }

    fn tick(&mut self) {
        let time = crate::simulation::core::time::TimeSystem::new();
        if let Some(parking) = &mut self.parking {
            self.agents.tick_with_parking(&self.allocator, &mut self.network, &mut self.graph, 0.1, &time, parking);
        } else {
            self.agents.tick(&self.allocator, &mut self.network, &mut self.graph, 0.1, &time);
        }
    }

    fn assert_free_at_home(&self) {
        let a = &self.agents;
        assert_eq!((a.current_building[0], a.activity[0], a.transit[0]), (0, ACTIVITY_HOME, TRANSIT_IN_BUILDING));
        assert_eq!(a.planned_target_building[0], usize::MAX);
        assert!(!a.departure_held(0) && !a.parking_trip[0].retry_pending);
        assert_eq!(super::super::replenishment::first_eligible_shopper(a, 0, &self.households.households[0]), 0);
    }
}

#[test]
fn car_visits_drive_next_door_and_home_while_the_barber_visit_walks() {
    use crate::simulation::economy::agents::{MODE_CAR, MODE_WALK};
    for parked in [true, false] {
        let mut street = VisitStreet::new(parked);
        street.serve();
        assert_eq!(street.agents.planned_target_building[0], 2);
        for i in 0..2 {
            if let Some(parking) = &street.parking {
                assert!(street.agents.release_visitor(i, &street.allocator, parking));
            } else {
                assert!(street.agents.release_departure(i));
            }
        }
        let mut walked = false;
        for target in [2, 0] {
            let mut drove = false;
            for _ in 0..4_000 {
                street.tick();
                let a = &street.agents;
                assert!(!a.cycling[0] && !a.cycling[1]);
                if a.transit[1] != TRANSIT_IN_BUILDING {
                    assert_eq!(a.transit_mode[1], MODE_WALK);
                    walked = true;
                }
                drove |= a.transit[0] != TRANSIT_IN_BUILDING && a.transit_mode[0] == MODE_CAR;
                if a.transit[0] == TRANSIT_IN_BUILDING && a.current_building[0] == target {
                    break;
                }
            }
            let a = &mut street.agents;
            assert!(drove, "parked {parked}, target {target}");
            assert_eq!((a.transit[0], a.current_building[0]), (TRANSIT_IN_BUILDING, target));
            if target == 2 {
                assert!(!street.households.end_service_visit(0, a, &street.allocator));
                assert_eq!(a.planned_target_building[0], 0);
            }
        }
        assert!(walked);
        assert_eq!(street.agents.current_building[1], 3);
        street.assert_free_at_home();
    }
}

#[test]
fn car_visits_without_a_free_car_are_counted_and_dropped() {
    for (parked, away) in [(true, true), (true, false), (false, false)] {
        let mut street = VisitStreet::new(parked);
        if away {
            street.take_car();
        } else {
            street.agents.parking_trip[0].vehicle = crate::simulation::core::handles::Handle::NONE;
            street.agents.has_car[0] = false;
        }
        street.serve();
        assert_eq!(street.households.visit_hour.failed_no_car, 1);
        assert_eq!(street.households.held_visitors.len(), 1);
        street.assert_free_at_home();
    }
}

#[test]
fn car_visits_cannot_use_the_sidewalk_when_the_bays_are_full() {
    let mut street = VisitStreet::new(true);
    street.parking.as_mut().unwrap().fill_test_fleet();
    street.serve();
    assert_eq!(street.households.visit_hour.failed_no_car, 0);
    street.assert_free_at_home();
}

// With every bay by its home taken while it was out, a visitor drives home to the kerb by its door
// and walks in from there (`TRAFFIC-64`); before, it walked home and left its car by the store.
#[test]
fn a_car_visitor_with_no_free_bay_at_home_drives_to_its_kerb() {
    use crate::simulation::economy::agents::{MODE_CAR, MODE_WALK};
    let mut street = VisitStreet::new(true);
    street.serve();
    assert!(street.agents.release_visitor(0, &street.allocator, street.parking.as_ref().unwrap()));
    for target in [2, 0] {
        let (mut drove, mut walked_in) = (false, false);
        for _ in 0..4_000 {
            street.tick();
            let a = &street.agents;
            let out = a.transit[0] != TRANSIT_IN_BUILDING;
            drove |= out && a.transit_mode[0] == MODE_CAR;
            walked_in |= out && drove && a.transit_mode[0] == MODE_WALK;
            if a.transit[0] == TRANSIT_IN_BUILDING && a.current_building[0] == target {
                break;
            }
        }
        assert!(drove && walked_in, "target {target}");
        assert_eq!(street.agents.current_building[0], target);
        if target == 2 {
            assert!(!street.households.end_service_visit(0, &mut street.agents, &street.allocator));
            street.parking.as_mut().unwrap().fill_test_fleet();
        }
    }
    let car = street.agents.parking_trip[0].vehicle;
    let parking = street.parking.as_ref().unwrap();
    assert!(parking.stored_car_home(car).is_some(), "the car waits off the map for a bay");
    street.assert_free_at_home();
}

#[test]
fn car_visits_lose_the_car_between_choice_and_departure() {
    let mut held = VisitStreet::new(true);
    held.serve();
    assert_eq!(held.agents.planned_target_building[0], 2);
    held.take_car();
    assert!(!held.agents.release_visitor(0, &held.allocator, held.parking.as_ref().unwrap()));
    held.assert_free_at_home();

    // Even after the scheduler releases the visitor the car can go before movement commits.
    for parked in [true, false] {
        let mut street = VisitStreet::new(parked);
        street.serve();
        assert_eq!(street.agents.planned_target_building[0], 2);
        assert!(street.agents.release_departure(0));
        street.take_car();
        street.tick();
        street.assert_free_at_home();
    }
}

#[test]
#[ignore = "manual matched release timing of retained household walking access"]
fn benchmark_retained_household_walking_access() {
    use crate::simulation::economy::agents::tick::BuildingWalkingAccess;
    use crate::simulation::economy::customers::ConsumerMarket;
    use std::hint::black_box;
    use std::time::Instant;
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    let policy = crate::simulation::economy::fiscal::CityFiscalPolicy::from_runtime_tuning(&tuning);
    let (graph, network) = simple_work_graph();
    let mut allocator = BuildingAllocator::new();
    let asset = register_test_asset(
        &mut allocator,
        "test",
        "retained_walk",
        ZoneClass::Residential,
    );
    for x in [0.0, 120.0] {
        allocator
            .buildings
            .push(make_building(x, ZoneType::Residential, &asset, 0.0));
    }
    allocator.rebuild_entrance_cache(&graph, &network.lane_system);
    let household = make_household(0, 2, 10.0, 10.0);
    for count in [1_024, 65_536] {
        let households: Vec<_> = (0..count)
            .map(|index| {
                let mut household = household.clone();
                household.home_building_id = index % 2;
                household
            })
            .collect();
        let mut market = ConsumerMarket::default();
        market.refresh(
            &households,
            &allocator,
            &catalog,
            &tuning,
            &policy,
            1_000_000.0,
            &network,
            &graph,
        );
        let walking = market.walking_proofs(&network).unwrap();
        let expected = std::array::from_fn::<_, 2, _>(|home| {
            BuildingWalkingAccess::at_entrance(
                &allocator.entrances[home],
                &network,
                &graph,
                walking,
            )
        });
        for (index, household) in households.iter().enumerate() {
            assert_eq!(
                market.household_walking_access(
                    index,
                    household.home_building_id,
                    &allocator,
                    &network
                ),
                Some(expected[household.home_building_id])
            );
        }
        for pair in 0..11 {
            for retained in if pair % 2 == 0 {
                [false, true]
            } else {
                [true, false]
            } {
                let start = Instant::now();
                for _ in 0..4 {
                    for (index, household) in households.iter().enumerate() {
                        let home = black_box(household.home_building_id);
                        let proof = if retained {
                            market
                                .household_walking_access(
                                    black_box(index),
                                    home,
                                    &allocator,
                                    &network,
                                )
                                .unwrap()
                        } else {
                            BuildingWalkingAccess::at_entrance(
                                &allocator.entrances[home],
                                &network,
                                &graph,
                                walking,
                            )
                        };
                        black_box(proof);
                    }
                }
                let query_ns = start.elapsed().as_secs_f64() * 1e9 / (4 * count) as f64;
                eprintln!(
                    "HOME_WALK {{\"households\":{count},\"pair\":{pair},\"retained\":{retained},\"query_ns\":{query_ns}}}"
                );
            }
        }
    }
}
