// SPDX-License-Identifier: GPL-3.0-or-later

//! A grown child moves out of its parents' home while it is somewhere else (`ECON-69`): indoors
//! it changes home at once, on foot or at work it goes to the new home from there, and out with
//! the household's car it waits until the car is back.

use super::*;
use crate::simulation::economy::agents::AGE_ADULT;
use crate::simulation::economy::households::MoveOutTotals;

// The vacant home a lot down the road.
const VACANT: usize = 2;

impl Commute {
    // The commuter with a father and a mother at home and a vacant home between home and work.
    fn with_parents() -> Self {
        let mut t = Self::with_lots_near_work(&[((-600.0, 0.0), (600.0, 0.0))], &[300.0]);
        let c = &mut t.c;
        let household = c.agents.household_id[t.agent];
        let day = c.time.day_index as i32;
        c.agents.agents.birth_day[t.agent] = day - 19;
        for age in [44, 45] {
            let door = c.allocator.entrances[t.home].door_pos;
            let parent =
                c.agents.spawn_housed_agent_with_age_group(t.home, door.x, door.y, AGE_ADULT);
            c.agents.agents.birth_day[parent] = day - age;
            c.agents.agents.parking_trip[parent].vehicle = c.agents.parking_trip[t.agent].vehicle;
            c.agents.assign_household_id(parent, household);
        }
        c.households.recount_every_household(&c.agents, &c.allocator);
        c.households.households[household].budget = 1_000.0;
        // A home an arriving family would be offered: residential, its flats sized.
        let id = c.allocator.buildings[VACANT].asset_id.clone();
        let mut manifest = c.allocator.registry.get(&id).unwrap().manifest.clone();
        manifest.building.as_mut().unwrap().flat_size_m2 = Some(80.0);
        c.allocator.registry.register("parking", manifest, String::new());
        c.allocator.buildings[VACANT].zone_type =
            crate::simulation::zoning::ZoneType::Residential;
        c.allocator.rebuild_zone_index();
        t
    }

    // Leaves the household's car to the parents, so the commuter walks.
    fn on_foot(&mut self) {
        self.c.agents.agents.parking_trip[self.agent].vehicle = Handle::NONE;
        self.c.agents.agents.has_car[self.agent] = false;
    }

    // The commuter's daily request, served at once.
    fn asks_to_move_out(&mut self) -> MoveOutTotals {
        let c = &mut self.c;
        c.households.move_outs_day = Default::default();
        c.households.request_move_out(self.agent, &c.agents);
        c.serve_housing_request_queue(c.time.absolute_slot(), 64);
        c.publish_parking_households();
        c.publish_parking_custody();
        assert!(c.households.move_outs.is_empty());
        c.households.move_outs_day
    }

    // It lives alone in the vacant home, and the parents and their car stay.
    fn moved_out(&self, parents_car: Handle<Vehicle>) {
        let (a, i) = (&self.c.agents, self.agent);
        let new = a.household_id[i];
        assert_eq!(a.home_building[i], VACANT);
        assert_eq!(a.work_building[i], self.work);
        assert_eq!(a.household_members(new).collect::<Vec<_>>(), [i]);
        assert_eq!(self.c.allocator.buildings[VACANT].occupancy, 1);
        let owner = self.c.households.handles.handle(new).to_bits();
        assert_eq!(self.car(), self.c.parking.household_car(owner));
        assert_ne!(self.car(), parents_car);
        let parents = a.household_id[i + 1];
        assert_ne!(parents, new);
        let owner = self.c.households.handles.handle(parents).to_bits();
        assert_eq!(self.c.parking.household_car(owner), parents_car);
        assert_eq!(a.home_building[i + 1], self.home);
        #[cfg(debug_assertions)]
        a.audit_has_car(&self.c.parking);
    }

    // `inside` cannot tell the walker's start from its end: it has no parking trip on either.
    fn walks_to(&mut self, building: usize) {
        self.tick_until("walked there", |c, i| {
            c.agents.transit[i] == TRANSIT_IN_BUILDING && c.agents.current_building[i] == building
        });
    }
}

const MOVED: MoveOutTotals = MoveOutTotals {
    asked: 1,
    moved: 1,
    no_job: 0,
    busy: 0,
    no_home: 0,
    unaffordable: 0,
    lapsed: 0,
};

// Indoors at the parents' home it stands in the new one at once.
#[test]
fn a_mover_at_home_is_in_its_new_home_at_once() {
    let mut t = Commute::with_parents();
    let car = t.car();
    t.c.agents.agents.planned_target_building[t.agent] = usize::MAX;
    assert_eq!(t.asks_to_move_out(), MOVED);
    t.moved_out(car);
    let (a, i) = (&t.c.agents, t.agent);
    assert_eq!((a.transit[i], a.current_building[i]), (TRANSIT_IN_BUILDING, VACANT));
}

// On foot, on the way to work and home again and on its access paths, and at work.
#[test]
fn a_mover_on_foot_or_at_work_goes_to_its_new_home() {
    for (homeward, transit) in [
        (false, TRANSIT_ACCESS_EGRESS),
        (false, TRANSIT_NETWORK),
        (false, TRANSIT_ACCESS_INGRESS),
        (false, TRANSIT_IN_BUILDING),
        (true, TRANSIT_ACCESS_EGRESS),
        (true, TRANSIT_NETWORK),
        (true, TRANSIT_ACCESS_INGRESS),
    ] {
        let what = format!("homeward {homeward}, transit {transit}");
        let mut t = Commute::with_parents();
        let car = t.car();
        t.on_foot();
        let (home, work, agent) = (t.home, t.work, t.agent);
        if homeward {
            t.walks_to(work);
            assert!(t.c.agents.request_parking_fixture_trip(agent, home));
            t.c.agents.release_departure(agent);
        }
        let end = if homeward { home } else { work };
        t.tick_until("reached the leg", |c, i| {
            let inside = transit == TRANSIT_IN_BUILDING;
            c.agents.transit[i] == transit
                && (inside && c.agents.current_building[i] == work
                    || !inside && c.agents.target_building[i] == end)
        });
        assert_eq!(t.c.agents.transit_mode[agent], MODE_WALK, "{what}");
        assert_eq!(t.asks_to_move_out(), MOVED, "{what}");
        t.moved_out(car);
        if !homeward {
            // It goes on to work first; after the shift, home is the new one.
            t.walks_to(work);
            let new_home = t.c.agents.home_building[agent];
            assert!(t.c.agents.request_parking_fixture_trip(agent, new_home));
            t.c.agents.release_departure(agent);
        }
        t.walks_to(VACANT);
    }
}

// Out with the household's car, on any leg and at work, it stays its parents' child until it has
// brought the car home; the next request moves it out and leaves the car.
#[test]
fn a_mover_out_with_the_car_waits_until_it_is_back() {
    let busy = MoveOutTotals { moved: 0, busy: 1, ..MOVED };
    let mut t = Commute::with_parents();
    let (home, work, agent, car) = (t.home, t.work, t.agent, t.car());
    t.on_the_road();
    assert_eq!(t.asks_to_move_out(), busy, "driving to work");
    t.inside(work);
    t.tick();
    assert_eq!(t.asks_to_move_out(), busy, "at work, the car outside");
    assert!(t.c.agents.request_parking_fixture_trip(agent, home));
    t.c.agents.release_departure(agent);
    t.driving();
    assert_eq!(t.asks_to_move_out(), busy, "driving home");
    assert_eq!((t.c.agents.home_building[agent], t.car()), (home, car));
    t.inside(home);
    t.tick();
    t.c.publish_parking_custody();
    t.trip_over_at(home);
    assert_eq!(t.asks_to_move_out(), MOVED);
    t.moved_out(car);
    assert!(t.c.parking.vehicle_place(car).is_some(), "the parents' car stands in its bay");
    assert_eq!(t.c.agents.current_building[agent], VACANT);
}
