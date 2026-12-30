// SPDX-License-Identifier: GPL-3.0-or-later

//! A car that loses its parking place while it turns in a junction (`TRAFFIC-57`): it plans from
//! the end of the road its connector leads onto and drives on, whatever it finds, and never stands
//! on the connector for a new plan.

use super::super::super::family_fixtures::{COMPOSITION, FRAME_S, SPEED, step_until};
use super::*;
use crate::simulation::economy::agents::AgentHandle;

// The lot short of the workplace, where the car is booked.
const LOT: usize = 2;
// The road on to the workplace past the lot, and the road home.
const BOTH_WAYS: [(f32, f32); 2] = [(300.0, 400.0), (-400.0, -300.0)];

impl Commute {
    // The commuter crossing the junction at x = 0 on a connector, booked into the lot short of its
    // workplace, whose own bays are taken by the cars returned. The pieces of road `cuts` went
    // while it drove up to the junction.
    fn turning_for_the_lot(cuts: &[(f32, f32)]) -> (Self, Vec<Handle<Vehicle>>) {
        let mut t = Self::with_lots_near_work(&pieces(), &[200.0]);
        let taken = t.fill_work_bays();
        t.cut_ahead_of_the_junction(cuts);
        assert!(t.booked_at_the_lot());
        (t, taken)
    }

    fn fill_work_bays(&mut self) -> Vec<Handle<Vehicle>> {
        let work = self.building_handle(self.work);
        let mut cars = Vec::new();
        while !self.at_the_lot(self.c.parking.first_free_candidate(work).unwrap().place) {
            let neighbour = self.c.debug_add_parking_commuter(self.work, self.home).unwrap();
            cars.push(self.c.agents.parking_trip[neighbour].vehicle);
        }
        cars
    }

    // The car, past the piece of road the way home would lose, plans again on its lane when the
    // pieces `cuts` go, and drives on into the junction.
    fn cut_ahead_of_the_junction(&mut self, cuts: &[(f32, f32)]) {
        let side = self.side();
        self.tick_until("drove up to the junction", |c, i| {
            c.agents.current_lane_id[i] != usize::MAX
                && (-290.0..-210.0).contains(&(c.agents.pos_x[i] * side))
        });
        for &(a, b) in cuts {
            self.cut(a, b);
        }
        self.in_the_junction();
    }

    fn at_the_lot(&self, place: Handle<crate::simulation::parking::Place>) -> bool {
        let curb = self.c.parking.place_curb(place).unwrap();
        (curb.x - self.side() * 250.0).abs() < 30.0
    }

    fn booked_at_the_lot(&self) -> bool {
        self.at_the_lot(self.c.agents.parking_trip[self.agent].destination)
    }

    // The lot goes with its bays, no road touched: the car keeps its connector.
    fn lose_the_lot(&mut self) {
        assert!(self.c.bulldoze_building(LOT));
        self.c.publish_pending_building_site_changes();
        assert!(self.on_a_connector(), "it is still turning");
    }

    // The movement pass's replan of the car failed here: it is frozen for its leg's recovery
    // (`delay_or_recover_after_network_replan_failure`), as a drop-off's is by itself once its
    // place goes. A resident's lost bay keeps its geometry for its trip, so its plan stands to
    // the connector's end; only a replan for another reason freezes it here.
    fn fail_its_replan(&mut self) {
        let a = &mut self.c.agents.agents;
        let trip = &mut a.parking_trip[self.agent];
        (trip.ready, trip.replan_needed) = (true, true);
        a.speed[self.agent] = 0.0;
    }

    fn on_a_connector(&self) -> bool {
        let lanes = &self.c.transit_network.lane_system.lanes;
        lanes
            .get(self.c.agents.current_lane_id[self.agent])
            .is_some_and(|lane| lane.edge_id == usize::MAX)
    }

    // Drives on until the car is off its connector: it stands there for less than a second at a
    // time, and moves as a car does.
    fn clears_the_junction(&mut self) {
        let (mut stood, mut last) = (0, self.position());
        while self.on_a_connector() {
            self.tick();
            let here = self.position();
            assert!((here.0 - last.0).hypot(here.1 - last.1) < 8.0, "it was moved");
            stood = if here == last { stood + 1 } else { 0 };
            assert!(stood < 10, "it stands on the connector: {:?}", self.row_by_road());
            last = here;
        }
    }

    // A drop-off car carrying a household of three to the workplace's building, on the connector,
    // to stop at the lot; `cuts` as above.
    fn drop_off_turning_for_the_lot(cuts: &[(f32, f32)]) -> (Self, AgentHandle) {
        let mut t = Self::with_lots_near_work(&pieces(), &[200.0]);
        // The commuter stays in.
        t.c.agents.agents.planned_target_building[t.agent] = usize::MAX;
        t.fill_work_bays();
        let border = node_at(&t.c, t.side() * -600.0);
        let pos = t.c.region_graph.node(border).pos;
        let i = t.c.agents.spawn_household_arrival_carrier(t.work, 3, COMPOSITION, border, pos.x, pos.z);
        t.c.agents.parking_trip[i].arrival_ownership = true;
        let c = &mut t.c;
        assert!(c.agents.start_parking_move_in(
            i,
            &mut c.parking,
            &c.allocator,
            &c.transit_network,
            &c.region_graph
        ));
        c.agents.release_departure(i);
        c.households.recount_pending_arrivals(&mut c.agents);
        t.agent = i;
        let carrier = t.c.agents.agent_handle(i);
        assert!(t.c.agents.parking_trip[i].drop_off);
        t.cut_ahead_of_the_junction(cuts);
        assert!(t.booked_at_the_lot());
        (t, carrier)
    }

    // The household steps out at the kerb before its door and the car leaves the map.
    fn drops_off_at_the_kerb(&mut self, carrier: AgentHandle) {
        let kerb = crate::simulation::economy::agents::tick::kerb_stop_entrance(
            &self.c.allocator.entrances[self.work],
            &self.c.region_graph,
            crate::simulation::economy::agents::tick::DROP_OFF_KERB_INSET_M,
        )
        .unwrap();
        let (work, c) = (self.work, &mut self.c);
        let formed = |c: &SimCore| {
            c.households.households.iter().any(|h| h.home_building_id == work && h.member_count == 3)
        };
        c.time.speed_multiplier = SPEED;
        c.schedule_trip(
            c.time.absolute_slot() + 1,
            crate::nodes::sim::core::trips::TripEvent::ArrivalCheck { carrier },
        );
        step_until(c, 12_000, formed);
        let driver = c.agents.resolve_agent(carrier).unwrap();
        let stop = (c.agents.pos_x[driver], c.agents.pos_y[driver]);
        assert!((stop.0 - kerb.door_pos.x).hypot(stop.1 - kerb.door_pos.y) < 1e-3, "at the kerb");
        step_until(c, 40_000, |c| c.agents.resolve_agent(carrier).is_none());
    }

    // The state the game before `TRAFFIC-57` saved such a car in: its recovery failed on the
    // connector and it waits for the next retry there.
    fn stand_as_an_older_save(&mut self) {
        let (i, handle) = (self.agent, self.c.agents.agent_handle(self.agent));
        self.fail_its_replan();
        self.c.agents.agents.parking_trip[i].retry_pending = true;
        self.c.agents.agents.next_replan_time[i] = f32::MAX;
        self.c.agents.parking_retries.push((handle, 30));
        self.c.schedule_parking_retries();
        let before = self.position();
        let path = temp_save_path("stands-on-a-connector");
        self.c.save_game_settled_at(path.to_str().unwrap(), None, 0).unwrap();
        self.c.load_game_internal(path.to_str().unwrap()).unwrap();
        std::fs::remove_file(path).unwrap();
        self.c.time.speed_multiplier = SPEED;
        self.agent = self.c.agents.resolve_agent(handle).unwrap();
        assert!(self.on_a_connector() && self.c.agents.parking_trip[self.agent].retry_pending);
        assert_eq!(self.position(), before);
        // Its retry comes due within the half hour.
        for _ in 0..60 * 60 * 5 {
            if !self.c.agents.parking_trip[self.agent].retry_pending {
                return;
            }
            self.c.step_frame(FRAME_S);
        }
        panic!("no retry came");
    }
}

// A resident's car, whether its old plan takes it off the connector or a failed replan froze it
// there. Before, the second stood there for good.
#[test]
fn a_car_that_loses_its_bay_on_a_connector_books_another_and_arrives() {
    for frozen in [false, true] {
        let (mut t, taken) = Commute::turning_for_the_lot(&[]);
        let work = t.work;
        t.c.parking.release(taken[0]);
        t.lose_the_lot();
        if frozen {
            t.fail_its_replan();
        }
        t.clears_the_junction();
        t.inside(work);
        assert!(t.c.parking.vehicle_place(t.car()).is_some(), "it parked");
    }
}

#[test]
fn a_drop_off_that_loses_its_place_on_a_connector_stops_at_the_kerb() {
    let (mut t, carrier) = Commute::drop_off_turning_for_the_lot(&[]);
    t.lose_the_lot();
    t.clears_the_junction();
    assert!(t.c.agents.parking_trip[t.agent].destination.is_none(), "to the kerb");
    t.drops_off_at_the_kerb(carrier);
}

// With no bay free where it goes, at home or at the lot, and the road on to work and home cut off:
// the car clears the junction, waits at the end of the road ahead with no bay booked, and drives
// home to the kerb once a road leads there (`TRAFFIC-64`).
#[test]
fn a_car_with_no_bay_anywhere_and_no_route_clears_the_junction_and_waits() {
    let (mut t, _) = Commute::turning_for_the_lot(&BOTH_WAYS);
    t.fill_home_bays();
    t.lose_the_lot();
    t.fail_its_replan();
    t.tick();
    t.clears_the_junction();
    t.tick_until("stood at the road's end", |c, i| c.agents.parking_trip[i].ready);
    assert_eq!(t.failure_lines().len(), 1, "{:#?}", t.failure_lines());
    t.rebuild(-400.0, -300.0);
    t.drives_home_to_the_kerb();
}

// As above with a bay free at home that no road reaches: it waits at the end of the road ahead
// (`TRAFFIC-34` (c)), saved and loaded on the connector on the way there, and drives home once the
// road is back.
#[test]
fn a_car_cut_off_on_a_connector_waits_at_the_end_of_the_road_ahead() {
    let (mut t, _) = Commute::turning_for_the_lot(&BOTH_WAYS);
    let home = t.home;
    t.lose_the_lot();
    let connector = &t.c.transit_network.lane_system.lanes[t.c.agents.current_lane_id[t.agent]];
    let ahead = connector.next_lanes[0];
    t.fail_its_replan();
    t.tick();
    assert!(t.on_a_connector() && t.c.agents.network_replan_failures[t.agent] > 0);
    t.continues_across_a_save("cut-off-on-a-connector", 20);
    t.clears_the_junction();
    t.tick_until("stood at the road's end", |c, i| c.agents.parking_trip[i].ready);
    let a = &t.c.agents;
    let lanes = &t.c.transit_network.lane_system.lanes;
    assert_eq!(a.lane_distance[t.agent], lanes[a.current_lane_id[t.agent]].length);
    let lines = t.failure_lines();
    assert_eq!(lines.len(), 1, "{lines:#?}");
    let stops = format!("no way home: stops at the end of lane {ahead},");
    assert!(lines[0].contains(&stops), "{}", lines[0]);
    t.rebuild(-400.0, -300.0);
    t.inside(home);
}

// A drop-off no road takes to its kerb stop waits at the end of the road ahead too, and brings the
// household in once the road is back.
#[test]
fn a_drop_off_cut_off_on_a_connector_waits_at_the_end_of_the_road_ahead() {
    let (mut t, carrier) = Commute::drop_off_turning_for_the_lot(&BOTH_WAYS[..1]);
    t.lose_the_lot();
    t.clears_the_junction();
    t.tick_until("stood at the road's end", |c, i| c.agents.parking_trip[i].ready);
    let a = &t.c.agents;
    let lanes = &t.c.transit_network.lane_system.lanes;
    assert_eq!(a.lane_distance[t.agent], lanes[a.current_lane_id[t.agent]].length);
    for _ in 0..200 {
        t.tick();
    }
    assert!(!t.on_a_connector(), "its retries leave it there");
    t.rebuild(300.0, 400.0);
    t.drops_off_at_the_kerb(carrier);
}

// A car saved while it stood on its connector, as the game before left it: its retry frees it.
#[test]
fn a_drop_off_saved_standing_on_a_connector_frees_itself() {
    let (mut t, carrier) = Commute::drop_off_turning_for_the_lot(&[]);
    t.lose_the_lot();
    t.stand_as_an_older_save();
    t.clears_the_junction();
    t.drops_off_at_the_kerb(carrier);
}

// As above with a resident, no bay being left where it was going: it drives home.
#[test]
fn a_resident_saved_standing_on_a_connector_frees_itself() {
    let (mut t, _) = Commute::turning_for_the_lot(&[]);
    let home = t.home;
    t.lose_the_lot();
    t.stand_as_an_older_save();
    t.clears_the_junction();
    t.inside(home);
}

// The drive on is the same at 1 and 8 workers: a resident with a bay to go to, one cut off, and a
// drop-off cut off.
#[test]
fn the_way_off_a_connector_is_the_same_at_1_and_8_workers() {
    for case in 0..3 {
        let run = |workers| {
            let mut t = match case {
                0 => Commute::turning_for_the_lot(&[]).0,
                1 => Commute::turning_for_the_lot(&BOTH_WAYS).0,
                _ => Commute::drop_off_turning_for_the_lot(&BOTH_WAYS).0,
            };
            t.lose_the_lot();
            t.fail_its_replan();
            let pool = rayon::ThreadPoolBuilder::new().num_threads(workers).build().unwrap();
            let mut rows = Vec::new();
            for _ in 0..600 {
                pool.install(|| {
                    t.c.agents.tick_with_parking(
                        &t.c.allocator,
                        &mut t.c.transit_network,
                        &mut t.c.region_graph,
                        0.1,
                        &t.c.time,
                        &mut t.c.parking,
                    )
                });
                t.c.schedule_parking_retries();
                rows.push(t.row());
            }
            assert!(!t.on_a_connector());
            rows
        };
        assert!(run(1) == run(8), "case {case}");
    }
}
