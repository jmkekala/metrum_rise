// SPDX-License-Identifier: GPL-3.0-or-later

//! `PARK-57`: a truck whose road is edited while it leaves its lane for a kerb stop loses its lane
//! point with its plan. It joins the near lane beside it again and still loads and leaves.

use super::kerb_freight_fixtures::kerb_stop;
use super::pull_over_fixtures::landing;
use super::*;
use crate::nodes::sim::core::street_scene::{add_road, dispatch_truck};
use crate::simulation::economy::agents::{
    ACCESS_PLAN_VALID, TRANSIT_ACCESS_INGRESS, TRANSIT_IN_BUILDING,
};
use crate::simulation::economy::logistics::CarrierClass;
use crate::simulation::network::road_types::RoadAttributes;
use crate::simulation::parking::ParkingTripPhase::AtKerb;

fn at(core: &SimCore, i: usize) -> Vector2 {
    Vector2::new(core.agents.pos_x[i], core.agents.pos_y[i])
}

fn stands(core: &SimCore, i: usize) -> bool {
    phase_of(core, i) == AtKerb
}

// A truck from the landing to the lot without a strip at its road's east end, in the tick in which
// it left its lane for the kerb stop there.
fn leaving_its_lane(gravel: bool, class: CarrierClass) -> (SimCore, usize) {
    let mut core = landing(gravel, 1.0, 0.0);
    let truck = dispatch_truck(&mut core, 0, 1, class).unwrap();
    tick_truck_until(&mut core, truck, off_its_lane);
    (core, truck)
}

fn off_its_lane(core: &SimCore, i: usize) -> bool {
    core.agents.transit[i] == TRANSIT_ACCESS_INGRESS
}

// A side road from (`x`, 0) to (`x`, `z`), on the side without lots: it splits the truck's road.
fn edit(core: &mut SimCore, truck: usize, x: f32, z: f32) {
    let side_road = [Vector2::new(x, 0.0), Vector2::new(x, z)];
    add_road(core, &side_road, RoadAttributes::DEFAULT.on_gravel(true)).unwrap();
    core.publish_road_tool_view();
    assert!(off_its_lane(core, truck) && !stands(core, truck));
    assert_eq!(core.agents.access_flags[truck] & ACCESS_PLAN_VALID, 0, "the edit drops the plan");
    assert_eq!(core.agents.planned_detach_lane_id[truck], u32::MAX, "and the lane point");
}

// Ticks until `done`, at most 6,000: how many, and the most the truck stood still at a stretch.
fn go_on(core: &mut SimCore, i: usize, done: impl Fn(&SimCore, usize) -> bool) -> (usize, usize) {
    let (mut ticks, mut still, mut longest) = (0, 0, 0);
    while !done(core, i) {
        let was = at(core, i);
        tick_agents(core);
        still = if at(core, i) == was { still + 1 } else { 0 };
        longest = longest.max(still);
        ticks += 1;
        assert!(ticks < 6_000, "it stands at {:?}, {:?}", at(core, i), phase_of(core, i));
    }
    (ticks, longest)
}

// Sends truck `i` from building `from`, where it has loaded, to building `to`, as its shipment's
// check does.
fn send(core: &mut SimCore, i: usize, from: usize, to: usize) -> bool {
    core.agents.route_freight_carrier_building_to_building(
        i,
        from,
        to,
        &core.allocator,
        &core.transit_network,
        &core.region_graph,
    )
}

// Three ticks on a free road: back at its lane point, the test for a gap that lets it in, and the
// tick in which it leaves the lane again.
const REJOIN_TICKS: usize = 3;

// A rigid truck and a truck and trailer, on gravel and on a street, a side road short of the lot
// and one opposite it: each stands at the building's kerb stop, no longer still on the way there
// than one whose road nobody edited and the joining of the lane, and drives home.
#[test]
fn a_truck_whose_road_is_edited_as_it_leaves_its_lane_loads_and_leaves() {
    for class in [CarrierClass::Truck, CarrierClass::Combination] {
        for gravel in [true, false] {
            let (mut unedited, same) = leaving_its_lane(gravel, class);
            let (_, stood) = go_on(&mut unedited, same, stands);
            for x in [75.0, 170.0] {
                let (mut core, truck) = leaving_its_lane(gravel, class);
                edit(&mut core, truck, x, -120.0);
                let from = at(&core, truck);
                tick_agents(&mut core);
                let back = at(&core, truck).distance_to(from);
                let (ticks, longest) = go_on(&mut core, truck, stands);
                assert!(longest <= stood + REJOIN_TICKS, "it stood for {longest} ticks");
                // Opposite the lot the split puts the door on the road's other half, whose near
                // lane ends short of the truck: it joins at that end.
                let stop = kerb_stop(&core, 1);
                assert!(at(&core, truck).distance_to(stop) < 0.05, "it stands at the stop");
                if x < 100.0 {
                    assert!(back < 0.5, "it goes {back} m back to its lane");
                    assert!(stop.distance_to(at(&unedited, same)) < 0.05);
                }
                core.transit_network.settle_cch();
                assert!(send(&mut core, truck, 1, 0), "it is sent home");
                let (home, _) = go_on(&mut core, truck, |core, i| {
                    assert_ne!(core.agents.transit[i], TRANSIT_IN_BUILDING);
                    stands(core, i) && at(core, i).x < 50.0
                });
                assert!(home > 100, "it drives there");
                eprintln!("EDIT {class:?} gravel {gravel} at {x}: {back:.2} m back to the lane, stands after {ticks} ticks, still {longest} against {stood}, home after {home}");
            }
        }
    }
}

// A truck that comes by the far lane is edited at every tick of its way across the road: it goes on
// from the near lane, on the stop's side.
#[test]
fn a_truck_whose_road_is_edited_as_it_crosses_goes_on_from_the_near_lane() {
    let crossing = || {
        let (mut core, _) = place_yard(false, "6");
        let id = core.allocator.buildings[0].asset_id.clone();
        core.place_service_building_internal(&id, 60.0, -40.0).unwrap();
        core.publish_pending_building_site_changes();
        let truck = dispatch_truck(&mut core, 0, 1, CarrierClass::Truck).unwrap();
        tick_truck_until(&mut core, truck, off_its_lane);
        (core, truck)
    };
    let (mut unedited, same) = crossing();
    assert_ne!(unedited.agents.crossing_lane[same], u32::MAX, "it crosses the near lane");
    let (across, _) = go_on(&mut unedited, same, stands);
    for into in 0..across {
        let (mut core, truck) = crossing();
        (0..into).for_each(|_| tick_agents(&mut core));
        edit(&mut core, truck, 90.0, 100.0);
        tick_agents(&mut core);
        assert!(at(&core, truck).y * kerb_stop(&core, 1).y > 0.0, "on the stop's side of the road");
        let (ticks, longest) = go_on(&mut core, truck, stands);
        eprintln!("EDIT crossing, {into} of {across} ticks in: stands after {ticks} more, still {longest}");
        assert!(longest <= REJOIN_TICKS, "it stood for {longest} ticks");
        assert!(at(&core, truck).distance_to(at(&unedited, same)) < 0.01);
    }
}

// A save made between the edit and the next tick, and one made a tick later, back at its lane
// point, run on as the running game.
#[test]
fn a_truck_whose_road_was_just_edited_round_trips_a_save() {
    for later in [0, 1] {
        let (mut core, truck) = leaving_its_lane(true, CarrierClass::Combination);
        edit(&mut core, truck, 75.0, -120.0);
        for _ in 0..later {
            tick_agents(&mut core);
        }
        let live = save_and_continue(&mut core, "kerb_edited", 100, 0, |_| {});
        assert!(live.last().unwrap().3.contains("AtKerb"), "it stands: {:?}", live.last());
    }
}
