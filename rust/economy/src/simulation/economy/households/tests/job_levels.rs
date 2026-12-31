// SPDX-License-Identifier: GPL-3.0-or-later

//! Jobs of several schooling levels in one workplace (`ECON-35`), on `mixed_jobs_source`.

use super::support::*;
use super::*;
use crate::simulation::economy::agents::tick::{
    TripQueryScratch, estimate_building_origin_trip_seconds_with_scratch,
};
use crate::simulation::economy::definitions::{
    EducationTier, TestEconomy, stand_on_test_economy,
};
use crate::simulation::economy::households::assert_worker_counts_match_assignments;
use std::sync::atomic::AtomicU32;

const NONE: u8 = EducationTier::None as u8;
const SCHOOL: u8 = EducationTier::Secondary as u8;
const DEGREE: u8 = EducationTier::Higher as u8;

// One home (building 0) and workplaces along one street, on the mixed catalog; every resident is
// a household of its own in the home.
struct Street {
    households: HouseholdSystem,
    allocator: BuildingAllocator,
    agents: AgentSystem,
    graph: RegionGraph,
    network: TransitNetwork,
}

impl Street {
    // `workplaces`: profile and funded jobs, 20 m apart in this order from the home on.
    fn new(workplaces: &[(&str, u32)]) -> Self {
        stand_on_test_economy(TestEconomy::MixedJobs);
        let catalog = load_runtime_economy_catalog().unwrap();
        let mut allocator = BuildingAllocator::new();
        let home = register_test_asset(&mut allocator, "test", "level_home", ZoneClass::Residential);
        let shop = register_test_asset(&mut allocator, "test", "level_shop", ZoneClass::Commercial);
        allocator
            .buildings
            .push(make_building(0.0, ZoneType::Residential, &home, 0.0));
        for (place, &(profile, funded)) in workplaces.iter().enumerate() {
            let x = 20.0 * (place + 1) as f32;
            let mut job = make_building(x, ZoneType::Commercial, &shop, 0.0);
            job.economy_profile_runtime_id = catalog.profile_for_id(profile).unwrap().runtime_id;
            job.funded_job_capacity = funded;
            allocator.buildings.push(job);
        }
        let (graph, network) = work_graph_to(20.0 * (workplaces.len() + 10) as f32);
        allocator.rebuild_entrance_cache(&graph, &network.lane_system);
        Self {
            households: HouseholdSystem::new(),
            allocator,
            agents: AgentSystem::new(),
            graph,
            network,
        }
    }

    fn move_in(&mut self, education: u8, children: u16) -> usize {
        let household = self.households.households.len();
        let mut family = make_household(0, 1 + children, 5.0, 5.0);
        family.adult_count = 1;
        family.child_count = children;
        if let Some(schooled) = usize::from(education).checked_sub(1) {
            family.unemployed_schooled[schooled] = 1;
        }
        self.households.households.push(family);
        let adult = self.agents.spawn_housed_agent(0, 0.0, 0.0);
        self.agents.assign_household_id(adult, household);
        self.agents.transit[adult] = TRANSIT_IN_BUILDING;
        self.agents.current_building[adult] = 0;
        self.agents.education[adult] = education;
        adult
    }

    // Everyone who may looks for work, in the order they moved in; the counts hold.
    fn search(&mut self) {
        self.households.assign_agent_workplaces_from_census(
            &mut self.agents,
            &mut self.allocator,
            &self.network,
            &self.graph,
            420,
        );
        assert_worker_counts_match_assignments(&self.agents, &self.allocator, &self.households);
    }

    // The workplace and job level of `agent`.
    fn job(&self, agent: usize) -> (usize, u8) {
        (self.agents.work_building[agent], self.agents.job_level[agent])
    }
}

// `UI-26`: a works in a street beyond a road without sidewalks. Its jobs count while no
// adult on foot who may hold them can walk there, with the adults on foot who may.
#[test]
fn jobs_beyond_a_road_without_sidewalks_are_cut_off_until_it_has_one() {
    use crate::simulation::network::graph::SidewalkSides;
    // One job of each level at the works, one without schooling in the street.
    let mut street = Street::new(&[("restaurant_small", 3), ("grocery_basic", 1)]);
    const WORKS: usize = 1;
    let ends = [500.0, 900.0]
        .map(|x| street.graph.add_node(Vector3::new(x, 0.0, 0.0), NodeType::Junction));
    street.graph.add_edge(make_road_edge(1, ends[0], 240.0, 500.0));
    street.graph.add_edge(make_road_edge(ends[0], ends[1], 500.0, 900.0));
    let works = &mut street.allocator.buildings[WORKS];
    (works.edge_idx, works.center_x) = (2, 700.0);
    street.allocator.building_handles.register_appended(3);
    let adults = [NONE, NONE, SCHOOL].map(|schooling| street.move_in(schooling, 0));
    let catalog = load_runtime_economy_catalog().unwrap();
    let count = |sidewalks, drivers: &[usize], street: &mut Street| {
        street.graph.edge_mut(1).set_sidewalks(sidewalks);
        street.graph.rebuild_adjacency_list();
        street.network.lane_system.rebuild(&mut street.graph);
        street.network.cch_graph = CchGraph::build(&street.graph);
        street.allocator.rebuild_entrance_cache(&street.graph, &street.network.lane_system);
        let households = &mut street.households;
        households.destination_topology = Default::default();
        households.destination_topology.refresh(&street.network, &street.graph);
        households.job_board = Default::default();
        households.job_board.members_for(7, &street.allocator, &catalog);
        let found = households.find_cut_off_jobs(
            &street.agents, &street.allocator, &street.graph, &catalog,
            |adult| drivers.contains(&adult),
        );
        assert!(found.jobs == 0 || found.workplace == street.allocator.building_handles.handle(WORKS));
        (found.adults, found.jobs, found.people())
    };
    assert_eq!(count(SidewalkSides::NONE, &[], &mut street), (3, 2, 2), "nobody has a degree");
    assert_eq!(count(SidewalkSides::NONE, &adults[2..], &mut street), (2, 1, 1), "one may drive");
    assert_eq!(count(SidewalkSides::NONE, &adults, &mut street), (0, 0, 0));
    assert_eq!(count(SidewalkSides::BOTH, &[], &mut street), (0, 0, 0), "joined");
}

// The design's four small cases: a workplace with one job of each level, who works there and
// whom it still hires.
#[test]
fn a_workplace_hires_whoever_one_of_its_free_jobs_admits() {
    for (present, places, hires) in [
        (&[DEGREE, NONE][..], &[DEGREE, NONE][..], [false, true, true]),
        (&[DEGREE, DEGREE], &[DEGREE, SCHOOL], [true, true, true]),
        (&[SCHOOL, SCHOOL], &[SCHOOL, NONE], [false, false, true]),
        (&[DEGREE, DEGREE, SCHOOL], &[DEGREE, SCHOOL, NONE], [false; 3]),
    ] {
        for searcher in [NONE, SCHOOL, DEGREE] {
            let mut street = Street::new(&[("restaurant_small", 3)]);
            let crew: Vec<_> = present.iter().map(|&tier| street.move_in(tier, 0)).collect();
            street.search();
            let held: Vec<_> = crew.iter().map(|&agent| street.job(agent)).collect();
            let expected: Vec<_> = places.iter().map(|&level| (1, level)).collect();
            assert_eq!(held, expected, "{present:?}");
            let last = street.move_in(searcher, 0);
            street.search();
            assert_eq!(
                street.job(last).0 == 1,
                hires[usize::from(searcher)],
                "{present:?}, then a searcher of tier {searcher}"
            );
        }
    }
}

// `ECON-76`: an adult without a job takes a workplace that has no worker before a nearer one that
// has some, below the wage that carries it, the job's level and whom the workplace serves.
#[test]
fn a_jobless_adult_takes_an_empty_workplace_before_a_nearer_one_with_workers() {
    const FACTORY: usize = 1;
    const FARM: usize = 2;
    const SHOP: usize = 3;
    // A factory of ten jobs with one worker, then an empty farm.
    let street = |shop: u32| {
        let jobs = [
            ("machinery_factory_basic", 10),
            ("grain_farm_basic", 2),
            ("grocery_basic", shop),
        ];
        let mut street = Street::new(&jobs);
        let first = street.move_in(NONE, 0);
        street.agents.assign_work_building(first, FACTORY, 9);
        street.allocator.add_worker(FACTORY, EducationTier::None, false);
        street.households.households[0].employed_adults = 1;
        street
    };
    let hired = |mut street: Street, education| {
        let adult = street.move_in(education, 0);
        street.search();
        (street.job(adult), street)
    };
    let (job, manned) = hired(street(0), NONE);
    assert_eq!(job, (FARM, NONE), "the farm has no worker");
    assert_eq!(hired(manned, NONE).0, (FACTORY, NONE), "with one worker it is the farther job");

    // One worker is in the shop already, so only whom it serves ranks it first.
    let mut served = street(2);
    let clerk = served.move_in(NONE, 0);
    served.search();
    assert_eq!(served.job(clerk).0, SHOP);
    assert_eq!(hired(served, NONE).0, (SHOP, NONE), "the shop serves households");
    assert_eq!(hired(street(0), SCHOOL).0, (FACTORY, SCHOOL), "the higher level");

    // An adult with a job, poor enough to look for a nearer one, goes by the commute as before.
    let mut settled = street(0);
    let adult = settled.move_in(NONE, 0);
    let mut far = settled.allocator.buildings[FACTORY].clone();
    far.center_x = 180.0;
    far.worker_count = 0;
    settled.allocator.buildings.push(far);
    let lanes = &settled.network.lane_system;
    settled.allocator.rebuild_entrance_cache(&settled.graph, lanes);
    settled.agents.assign_work_building(adult, 4, 0);
    settled.allocator.add_worker(4, EducationTier::None, false);
    let household = &mut settled.households.households[1];
    (household.employed_adults, household.gross_daily_wages) = (1, 90.0);
    (household.budget, household.stock, household.stock_days) = (0.0, 0.0, 0.0);
    settled.search();
    assert_eq!(settled.job(adult), (FACTORY, NONE), "an adult with a job is not sent to the farm");
}

// `CIV-04`: with one of its four workers ill a factory makes three quarters and has no free job;
// the count of its ill follows them through recovery, release, hire and death.
#[test]
fn an_ill_worker_keeps_the_job_and_its_work_stays_undone() {
    const FACTORY: usize = 1;
    let mut street = Street::new(&[("machinery_factory_basic", 4)]);
    let catalog = load_runtime_economy_catalog().unwrap();
    let profile = catalog.profile_for_id("machinery_factory_basic").unwrap();
    for input in &profile.inputs {
        let factory = &mut street.allocator.buildings[FACTORY];
        factory.set_inventory_units(input.resource_runtime_id, input.units_per_day);
    }
    let crew = [(); 4].map(|()| street.move_in(DEGREE, 0));
    street.search();
    assert!(crew.iter().all(|&worker| street.job(worker).0 == FACTORY));
    let output = |street: &Street| {
        let factory = &street.allocator.buildings[FACTORY];
        building_operation_factors(&catalog, factory, profile).throughput_factor
    };
    let set_ill = |street: &mut Street, worker: usize, ill: bool| {
        street.agents.agents.ill[worker] = u8::from(ill);
        street.allocator.count_ill_worker(street.agents.work_building[worker], ill);
    };
    let ill_workers = |street: &Street| {
        let factory = &street.allocator.buildings[FACTORY];
        (factory.ill_workers, factory.worker_count)
    };
    let full = output(&street);
    assert_eq!(full, 4.0 / profile.worker_capacity as f32);
    set_ill(&mut street, crew[0], true);
    assert_eq!(output(&street), full * 0.75);

    let jobless = street.move_in(DEGREE, 0);
    street.search();
    assert_eq!(street.job(jobless).0, usize::MAX, "an ill worker's job is not free");
    let free = street.allocator.buildings[FACTORY].free_jobs_by_level(profile, 4);
    assert_eq!((free, ill_workers(&street)), ([0; 3], (1, 4)));
    set_ill(&mut street, crew[0], false);
    assert_eq!(output(&street), full);

    set_ill(&mut street, crew[1], true);
    super::super::employment::release_worker(
        &mut street.households.households,
        &mut street.agents,
        &mut street.allocator,
        crew[1],
        FACTORY,
    );
    assert_worker_counts_match_assignments(&street.agents, &street.allocator, &street.households);
    assert_eq!((ill_workers(&street), output(&street)), ((0, 3), full * 0.75));
    // Whichever of the two ill people without a job takes the free one.
    set_ill(&mut street, jobless, true);
    street.search();
    assert_eq!((ill_workers(&street), output(&street)), ((1, 4), full * 0.75));
    let hired = [crew[1], jobless].into_iter().find(|&adult| street.job(adult).0 == FACTORY);
    street.agents.remove_dead_resident(hired.unwrap(), &mut street.allocator);
    assert_eq!((ill_workers(&street), output(&street)), ((0, 3), full * 0.75));
}

// After the funded jobs fell a level holds more than its count: nobody is moved or hired there,
// and the places left are never more than all the free jobs.
#[test]
fn a_level_above_its_count_hires_nobody_until_its_holders_leave() {
    let mut street = Street::new(&[("restaurant_small", 6)]);
    for tier in [DEGREE, DEGREE, SCHOOL] {
        street.move_in(tier, 0);
    }
    street.search();
    let catalog = load_runtime_economy_catalog().unwrap();
    let restaurant = catalog.profile_for_id("restaurant_small").unwrap();
    let free = |street: &Street, funded| {
        street.allocator.buildings[1].free_jobs_by_level(restaurant, funded)
    };
    assert_eq!(restaurant.jobs_by_level(6), [2, 2, 2]);
    assert_eq!(street.allocator.buildings[1].workers_by_level(), [0, 1, 2]);
    assert_eq!(free(&street, 6), [2, 1, 0]);
    // Jobs 2, 1, 1: the degree jobs are one over, the only free place is without schooling.
    assert_eq!(restaurant.jobs_by_level(4), [2, 1, 1]);
    assert_eq!(free(&street, 4), [1, 0, 0]);
    assert_eq!(free(&street, 3), [0, 0, 0]);
}

// Forty degree holders with the lower jobs of a grocery, whose locks end 5 to 9 days
// after hiring: degree jobs open farther off the day after, at workplaces that serve no
// household, and each moves when its lock ends, nine days after the opening at most.
#[test]
fn a_worker_below_its_schooling_moves_up_when_its_lock_ends() {
    let mut street = Street::new(&[("grocery_basic", 40), ("electronics_plant_basic", 0)]);
    // The grocery's 8 school jobs go to those who look first.
    let people: Vec<_> = (0..40).map(|_| street.move_in(DEGREE, 0)).collect();
    street.search();
    let levels = |street: &Street| {
        let mut count = [0; 3];
        people.iter().for_each(|&i| count[usize::from(street.agents.job_level[i])] += 1);
        count
    };
    assert_eq!(levels(&street), [32, 8, 0]);
    street.allocator.buildings[2].funded_job_capacity = 200;
    let mut moved = [0; 11];
    for moved_on_day in &mut moved[1..] {
        street.agents.settlement_days += 1;
        let before = levels(&street)[2];
        street.search();
        *moved_on_day = levels(&street)[2] - before;
    }
    assert_eq!(moved.iter().sum::<usize>(), 40, "{moved:?}");
    assert!(moved[..5].iter().all(|&count| count == 0) && moved[10] == 0, "{moved:?}");
    assert!(people.iter().all(|&i| street.job(i) == (2, DEGREE)));
}

// A free job of a higher level in a worker's own workplace is a promotion: the same workplace,
// the level and its wage changed, the number of workers not.
#[test]
fn a_worker_is_promoted_inside_its_workplace() {
    let mut street = Street::new(&[("restaurant_small", 2)]);
    let worker = street.move_in(DEGREE, 0);
    street.search();
    assert_eq!(street.job(worker), (1, SCHOOL), "two jobs hold no degree job");
    street.allocator.buildings[1].funded_job_capacity = 3;
    street.agents.settlement_days += 9;
    street.search();
    assert_eq!(street.job(worker), (1, DEGREE));
    let building = &street.allocator.buildings[1];
    assert_eq!((building.worker_count, building.workers_by_level()), (1, [0, 0, 1]));
    let catalog = load_runtime_economy_catalog().unwrap();
    let restaurant = catalog.profile_for_id("restaurant_small").unwrap();
    street
        .households
        .recount_every_household(&street.agents, &street.allocator);
    assert_eq!(
        street.households.households[0].gross_daily_wages,
        restaurant.average_daily_wage() * 2.0
    );
    // At the top of its schooling it stays, whatever opens below.
    street.allocator.buildings[1].funded_job_capacity = 6;
    street.agents.settlement_days += 9;
    street.search();
    assert_eq!(street.job(worker), (1, DEGREE));
}

// One key for each level up to a searcher's schooling, from its job's level up, and none for a
// level without an open job in the city.
#[test]
fn a_level_without_an_open_job_makes_no_key() {
    let keys = |street: &mut Street| {
        street.search();
        std::mem::take(&mut street.households.job_hour).0
    };
    let mut office = Street::new(&[("office_small", 2)]);
    office.move_in(NONE, 0);
    office.move_in(DEGREE, 0);
    assert_eq!(keys(&mut office), [0, 1, 1], "an office has no job without schooling");
    assert_eq!(office.job(0), (usize::MAX, NONE));
    assert_eq!(office.job(1), (1, DEGREE));
    let mut kiosk = Street::new(&[("grocery_kiosk", 2)]);
    let worker = kiosk.move_in(DEGREE, 0);
    assert_eq!(keys(&mut kiosk), [1, 0, 0]);
    kiosk.agents.settlement_days += 9;
    kiosk.agents.job_level[worker] = SCHOOL;
    kiosk.allocator.buildings[1].schooled_workers = [1, 0];
    assert_eq!(keys(&mut kiosk), [0; 3], "nobody looks below its level");
}

// `ECON-23` stands above the level: a parent of five whose 90 wage carries the family stays off
// a school job of 78 that does not; a single adult takes it.
#[test]
fn a_carrying_wage_is_not_given_up_for_a_higher_level() {
    for (children, ends) in [(5, (1, NONE)), (0, (2, SCHOOL))] {
        let mut street = Street::new(&[("grocery_basic", 1), ("personal_service_small", 0)]);
        let worker = street.move_in(SCHOOL, children);
        street.search();
        assert_eq!(street.job(worker), (1, NONE));
        street.allocator.buildings[2].funded_job_capacity = 2;
        street.agents.settlement_days += 9;
        street
            .households
            .recount_every_household(&street.agents, &street.allocator);
        // The fixture's household has no children among the agents.
        street.households.households[0].member_count = 1 + children;
        street.households.households[0].child_count = children;
        street.search();
        assert_eq!(street.job(worker), ends, "{children} children");
    }
}

// The options kept for each level, by foot and by car, are the best of an exhaustive search over
// every workplace with a free job of the level.
#[test]
fn the_options_of_each_level_equal_an_exhaustive_search() {
    let profiles = [
        "grocery_basic",
        "machinery_factory_basic",
        "electronics_plant_basic",
        "grocery_kiosk",
        "restaurant_small",
        "office_small",
    ];
    let workplaces: Vec<_> = (0..180)
        .map(|place| (profiles[place * 7 % 6], (place * 5 % 13) as u32))
        .collect();
    let mut street = Street::new(&workplaces);
    // Workers by level, some levels full, some above their count.
    for (place, building) in street.allocator.buildings[1..].iter_mut().enumerate() {
        building.schooled_workers = [(place % 3) as u32, (place % 4 / 3 * 2) as u32];
        building.worker_count = (place % 5) as u32 + building.schooled_workers.iter().sum::<u32>();
    }
    let catalog = load_runtime_economy_catalog().unwrap();
    let mut kept = [0; 3];
    for has_car in [false, true] {
        let agent = street.move_in(DEGREE, 0);
        street.agents.has_car[agent] = has_car;
        for level in EducationTier::ALL {
            let mut all = Vec::new();
            for work in 1..street.allocator.buildings.len() {
                let building = &street.allocator.buildings[work];
                let profile = catalog
                    .profile_by_runtime_id(building.economy_profile_runtime_id)
                    .unwrap();
                let funded = building.funded_job_capacity;
                if building.free_jobs_by_level(profile, funded)[level as usize] == 0 {
                    continue;
                }
                let mut scratch = TripQueryScratch::default();
                scratch.prepare(&street.network, &street.graph);
                let seconds = estimate_building_origin_trip_seconds_with_scratch(
                    0,
                    work,
                    has_car,
                    &street.allocator,
                    &street.network,
                    &street.graph,
                    &AtomicU32::new(0),
                    None,
                    &mut scratch,
                )
                .unwrap();
                all.push((
                    !["grocery_basic", "grocery_kiosk", "restaurant_small"]
                        .contains(&profile.id.as_str()),
                    seconds.min(1_800),
                    std::cmp::Reverse((profile.daily_wage(level) * 100.0) as u32),
                    std::cmp::Reverse(funded),
                    std::cmp::Reverse(funded - building.worker_count),
                    work,
                ));
            }
            all.sort_unstable();
            // Of 24 places at most 16 are for workplaces that serve households while others are
            // left for the rest.
            let serving = all.partition_point(|option| !option.0);
            let others = (all.len() - serving).min(24 - serving.min(16));
            let mut expected: Vec<_> = all[..serving.min(24 - others)].to_vec();
            expected.extend(&all[serving..][..others]);
            let expected: Vec<_> = expected.iter().map(|option| option.5).collect();
            kept[level as usize] += expected.len();
            assert_eq!(
                street.households.home_job_option_buildings(
                    agent,
                    &street.agents,
                    &mut street.allocator,
                    &street.network,
                    &street.graph,
                    &catalog,
                    level,
                ),
                expected,
                "has_car={has_car} {level:?}: {} open",
                all.len()
            );
        }
    }
    assert!(kept.iter().all(|&options| options > 24), "{kept:?}");
}
