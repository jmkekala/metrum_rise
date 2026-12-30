// SPDX-License-Identifier: GPL-3.0-or-later

//! What unhappy households do (`CIV-03`, `docs/happiness.md`): a better home, and leaving.

use super::support::*;
use super::*;
use crate::simulation::economy::demand::DemandSystem;
use crate::simulation::economy::households::UnhappyReviews;
use crate::simulation::economy::households::happiness::{CityHappiness, LEFT_DAYS};
use crate::simulation::economy::households::happiness_fixtures::Air;

// Homes of one household along the x axis, all free but the first, and a workplace after them.
struct Street {
    households: HouseholdSystem,
    agents: AgentSystem,
    allocator: BuildingAllocator,
    air: Air,
    work: usize,
}

impl Street {
    // The household has one worker, reserves for any first-level home and `score`.
    fn new(homes: &[f32], work: f32, score: u8) -> Self {
        let mut allocator = BuildingAllocator::new();
        let home = register_test_residential_asset_with_capacity(&mut allocator, "test", "one", 1);
        for &x in homes {
            allocator.buildings.push(make_building(x, ZoneType::Residential, &home, 0.0));
        }
        allocator.buildings[0].occupancy = 1;
        allocator.buildings.push(make_building(work, ZoneType::Industrial, "none", 0.0));
        allocator.rebuild_zone_index();
        let mut households = HouseholdSystem::new();
        let mut family = make_household(0, 1, 100.0, 5.0);
        family.happiness.score = score;
        family.gross_daily_wages = 1_000.0;
        households.households.push(family);
        let mut agents = AgentSystem::new();
        let worker = agents.spawn_housed_agent(0, homes[0], 0.0);
        agents.assign_household_id(worker, 0);
        agents.work_building[worker] = homes.len();
        Self { households, agents, allocator, air: Air::clear(), work: homes.len() }
    }

    // The home it has after one review with a trip to work of `minutes`.
    fn home_after_review(&mut self, minutes: u16) -> usize {
        self.agents.cached_commute_minutes[0] = minutes;
        self.households.resolve_household_housing_in(
            self.air.view(),
            &mut self.agents,
            &mut self.allocator,
        );
        let home = self.households.households[0].home_building_id;
        assert_eq!(self.agents.home_building[0], home);
        assert_eq!(self.agents.work_building[0], self.work, "it keeps its job");
        let occupied: Vec<_> =
            (0..self.work).filter(|&i| self.allocator.buildings[i].occupancy > 0).collect();
        assert_eq!(occupied, [home]);
        home
    }
}

// Full smoke, 25 points, west of 200 and about 17 points west of 400.
fn smoky(street: &mut Street) {
    street.air.smoke_west_of(400.0, 41.0);
    street.air.smoke_west_of(200.0, 60.0);
}

// Under 40 a family leaves the smoke for the nearest home that costs it 10 points less, not for a
// nearer one that costs a little less; at 40 it stays, and so does one without such a home within
// 2 km.
#[test]
fn an_unhappy_family_leaves_the_smoke_for_the_nearest_clean_home() {
    let homes = [100.0, 150.0, 300.0, 900.0, 700.0];
    let mut street = Street::new(&homes, 120.0, 39);
    smoky(&mut street);
    assert_eq!(street.home_after_review(20), 4);
    let day = std::mem::take(&mut street.households.unhappy_reviews_day);
    assert_eq!(day, UnhappyReviews { searches: [1, 0], moved: [1, 0] });
    // Nothing there costs it 10 points: it stays, unhappy as it is.
    assert_eq!(street.home_after_review(20), 4);
    assert_eq!(street.households.unhappy_reviews_day, UnhappyReviews::default());

    let mut content = Street::new(&homes, 120.0, 40);
    smoky(&mut content);
    assert_eq!(content.home_after_review(400), 0);
    assert_eq!(content.households.unhappy_reviews_day, UnhappyReviews::default());

    let mut alone = Street::new(&[100.0, 300.0, 2_700.0], 120.0, 0);
    smoky(&mut alone);
    assert_eq!(alone.home_after_review(20), 0);
    assert_eq!(alone.households.unhappy_reviews_day, UnhappyReviews { searches: [1, 0], moved: [0, 0] });
}

// Without that much smoke an unhappy family with a long trip takes the home nearest its work, if
// it is less than half as far from it and has no more smoke; a trip that costs less moves nobody.
#[test]
fn an_unhappy_family_with_a_long_trip_moves_nearer_its_work() {
    // 2,000 m from work; the others 1,010 m, 990 m and 600 m, the last in light smoke.
    let homes = [3_000.0, 2_010.0, 1_990.0, 400.0];
    let mut street = Street::new(&homes, 1_000.0, 39);
    street.air.smoke_west_of(500.0, 10.0);
    assert_eq!(street.home_after_review(180), 0, "it costs nothing yet");
    assert_eq!(street.home_after_review(181), 2);
    let day = street.households.unhappy_reviews_day;
    assert_eq!(day, UnhappyReviews { searches: [0, 1], moved: [0, 1] });
    assert_eq!(street.agents.cached_commute_minutes[0], 0, "its trip is estimated anew");

    let mut nowhere = Street::new(&[3_000.0, 2_010.0], 1_000.0, 0);
    assert_eq!(nowhere.home_after_review(500), 0);
}

// Under 20 a family with a home may leave, one without a home by its own rules alone; the queue
// asks again, and only those it removes for that are remembered, for ten days.
#[test]
fn very_unhappy_families_leave_and_are_remembered_for_ten_days() {
    let policy = DemandSystem::new().household_exit_policy();
    let mut street = Street::new(&[0.0, 50.0, 100.0], 200.0, 19);
    let mut also_unhappy = make_household(1, 1, 100.0, 5.0);
    also_unhappy.happiness.score = 0;
    let mut homeless = make_household(usize::MAX, 1, 100.0, 5.0);
    homeless.happiness.score = 0;
    let mut long_homeless = homeless.clone();
    long_homeless.happiness.score = 90;
    long_homeless.unhoused_days_elapsed = policy.max_unhoused_days;
    let households = &mut street.households;
    households.households.extend([also_unhappy, homeless, long_homeless]);
    households.handles.register_appended(4);
    street.allocator.buildings[1].occupancy = 1;
    let eligible = |households: &HouseholdSystem, allocator: &BuildingAllocator| -> Vec<bool> {
        (0..4).map(|id| households.exit_eligible(id, policy, allocator)).collect()
    };
    assert_eq!(eligible(households, &street.allocator), [true, true, false, true]);
    (0..4).for_each(|id| households.queue_exit(id));
    households.households[0].happiness.score = 20;
    let left =
        households.serve_departures(4, policy, &mut street.agents, &mut street.allocator);
    assert_eq!((left, households.households.len()), (2, 2));
    assert_eq!(street.allocator.buildings[1].occupancy, 0);
    // One that died out, or whose home was undone, is not remembered.
    households.remove_households(&mut vec![1], &mut street.agents, &mut street.allocator);
    let mut days = Vec::new();
    for _ in 0..=LEFT_DAYS {
        days.push(households.left_by_day.iter().sum::<u32>());
        households.close_calendar_day();
    }
    assert_eq!(days, [2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 0]);
}

// Fewer newcomers for the same jobs under a mean of 40, more from 65, and the usual pace for a city
// of under 50 households; those who left count with nothing, so their leaving never lifts the mean.
#[test]
fn the_citys_mean_paces_its_newcomers() {
    let tuning = load_runtime_economy_tuning().unwrap().happiness.clone();
    let city = |households: u32, scores: u32, left: u32| {
        CityHappiness { households, scores, unhappy: 0, left }
    };
    let thirds = |households, scores, left| city(households, scores, left).newcomer_thirds(&tuning);
    assert_eq!(thirds(100, 3_999, 0), 2);
    assert_eq!(thirds(100, 4_000, 0), 3);
    assert_eq!(thirds(100, 6_499, 0), 3);
    assert_eq!(thirds(100, 6_500, 0), 4);
    assert_eq!([thirds(49, 0, 0), thirds(49, 4_900, 0), thirds(0, 0, 9)], [3; 3]);
    assert_eq!([thirds(100, 5_000, 25), thirds(100, 5_000, 26)], [3, 2]);
    // A day's newcomers of an unhappy, a usual and a happy city: exactly two, three and four
    // thirds, with no open job, with a few and with many.
    for (open_jobs, an_hour) in [(0, 1), (24, 1), (25, 2), (240, 10), (2_390, 100)] {
        let day = [3_000, 5_000, 7_000].map(|scores| {
            let let_in = |hour| city(100, scores, 0).newcomers(open_jobs, hour, &tuning);
            (0..24).map(let_in).sum::<u32>()
        });
        assert_eq!(day, [16, 24, 32].map(|hours| hours * an_hour), "{open_jobs} open jobs");
    }
    // The usual pace is the same in every hour.
    assert!((0..24).all(|hour| city(100, 5_000, 0).newcomers(25, hour, &tuning) == 2));
    let city = CityHappiness { households: 100, scores: 5_000, unhappy: 0, left: 0 };
    assert_eq!(city.mean(), Some(50.0));
    // Ten with a score of 5 leave.
    let after = CityHappiness { households: 90, scores: 4_950, unhappy: 0, left: 10 };
    assert_eq!(after.mean(), Some(49.5));
    assert_eq!(CityHappiness::default().mean(), None);
    // The page's whole numbers: 5,000 / 101 = 49.5 and 17 of 200 = 8.5 % round up.
    let page = |households, scores, unhappy, left| {
        CityHappiness { households, scores, unhappy, left }.shown()
    };
    assert_eq!(page(100, 5_000, 0, 1), Some([50, 0]));
    assert_eq!(page(200, 9_000, 17, 0), Some([45, 9]));
    assert_eq!(page(3, 60, 3, 0), Some([20, 100]));
    assert_eq!(page(0, 0, 0, 9), None, "nobody lives here");
}
