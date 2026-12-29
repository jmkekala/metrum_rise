// SPDX-License-Identifier: GPL-3.0-or-later

//! A level change on a lot in use (`BUILD-09`, `docs/demand.md`, `docs/traffic.md` "Edits and
//! towing"): it waits for every car that stands on, is booked into or leaves the lot, and a
//! walker whose door moves under it walks on without a jump. Houses of the painted town with a
//! wider form, or a true twin, one level up.

use super::balance_fixtures::queue_fitting_level_change_skipping;
use super::parcel_life_fixtures::{changed_pack, index_of, landed};
use super::*;
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::buildings::allocator::placement::parcel_slot::fixtures::{HOUSE, HOUSE_LEFT};
use crate::nodes::sim::city_tests::parcel_slot::fixtures::painted_town;
use crate::simulation::core::handles::Handle;
use crate::simulation::economy::agents::{
    ACCESS_PLAN_VALID, MODE_WALK, TRANSIT_ACCESS_EGRESS, TRANSIT_ACCESS_INGRESS,
    TRANSIT_IN_BUILDING, TRANSIT_NETWORK, walker_gait::walker_speed,
};
use crate::simulation::network::lanes::geometry::agent_lane_position;
use crate::simulation::parking::{ParkingTrip, ParkingTripPhase, Place, Vehicle};
use crate::simulation::zoning::profiles::ZoneDensity;

const DELTA_S: f32 = 0.1;

// The painted town's houses on their built parcels, the pack's only two assets `form` as the
// `house_1` that lands and `house_1` itself a level up: a wider form's rectangle is not its
// target's, so a change moves the door and the place; `house_1` changes to its true twin.
fn houses(form: &str) -> (SimCore, Vec<u64>) {
    let mut core = painted_town();
    let pack = changed_pack(&core, "", false);
    let of = |id: &str| {
        (pack.iter())
            .find(|(pack, manifest, _)| format!("{pack}:{}", manifest.asset_id) == id)
            .unwrap()
            .clone()
    };
    let mut higher = of(HOUSE);
    let mut base = of(form);
    base.1.asset_id = higher.1.asset_id.clone();
    base.1.asset_set = higher.1.asset_set.clone();
    let building = base.1.building.as_mut().unwrap();
    building.level = 1;
    // no level change leads to a form with the retired key
    building.corner_side = None;
    higher.1.asset_id += "_level_2";
    let target = higher.1.building.as_mut().unwrap();
    target.level = 2;
    // a target must have the standing lot's cells, which no generated plot reads
    target.lot_width_cells = building.lot_width_cells;
    target.lot_depth_cells = building.lot_depth_cells;
    core.replace_asset_registry(vec![base, higher]);
    let houses: Vec<u64> = landed(&mut core).into_iter().map(|(house, _)| house).collect();
    for &house in &houses {
        // finished, so its lot has its places
        core.complete_construction_site(index_of(&core, house).unwrap());
    }
    (core, houses)
}

fn tick(core: &mut SimCore) {
    core.agents.tick_with_parking(
        &core.allocator,
        &mut core.transit_network,
        &mut core.region_graph,
        DELTA_S,
        &core.time,
        &mut core.parking,
    );
}

// Queues the level change that fits `house` now, if one does, and serves it as its minute of the
// removal window does; whether it was applied.
fn change(core: &mut SimCore, house: u64) -> Option<bool> {
    let index = index_of(core, house).unwrap();
    let others: Vec<usize> = (0..core.allocator.buildings.len()).filter(|&i| i != index).collect();
    queue_fitting_level_change_skipping(core, None, &others)?;
    let level = core.allocator.buildings[index].level;
    core.serve_level_change_queue(1, &mut ());
    assert!(core.demand.level_change_requests.is_empty(), "applied or dropped, never kept");
    Some(core.allocator.buildings[index].level != level)
}

type Lot = (String, [u32; 4], Vec<Handle<Place>>, Vec<[u32; 2]>);

// What a car on the lot must not see move: the house's asset and pose, its places and theirs.
fn lot(core: &SimCore, house: u64) -> Lot {
    let b = &core.allocator.buildings[index_of(core, house).unwrap()];
    (
        b.asset_id.clone(),
        [b.center_x, b.center_y, b.facing_dir.x, b.facing_dir.y].map(f32::to_bits),
        core.parking.building_places(house),
        (core.parking.source_points(house).iter()).map(|p| p.map(f32::to_bits)).collect(),
    )
}

// A household's car standing in `place`.
fn parked(core: &mut SimCore, place: Handle<Place>, at: [f32; 2]) -> Handle<Vehicle> {
    let car = (1..)
        .map(|owner| core.parking.assign_household(owner, ZoneDensity::Low, at))
        .find(|car| !car.is_none())
        .unwrap();
    assert!(core.parking.occupy(car, place));
    car
}

// A resident of `from` sets off for its car, standing at `source`, to drive it to `to`'s place
// `destination`. Its agent.
fn drive(
    core: &mut SimCore,
    car: Handle<Vehicle>,
    (from, source): (u64, Handle<Place>),
    (to, destination): (u64, Handle<Place>),
) -> usize {
    let from = index_of(core, from).unwrap();
    let door = core.allocator.entrances[from].door_pos;
    let id = core.agents.spawn_housed_agent(from, door.x, door.y);
    let agent = core.agents.handles.handle(id);
    assert!(core.parking.reserve_trip(car, agent, destination));
    core.agents.agents.parking_trip[id] = ParkingTrip {
        vehicle: car,
        source,
        destination,
        target: to,
        phase: ParkingTripPhase::WalkToCar,
        ..Default::default()
    };
    core.agents
        .start_parking_walk(
            id,
            from,
            &core.parking,
            &core.allocator,
            &core.transit_network,
            &core.region_graph,
        )
        .expect("the walk to the car is planned");
    id
}

/// Rule C: a house's level change is dropped and counted while a car of its lot is parked, booked
/// in, walked to, pulling out or pulling in, the house and its places standing to the bit; once
/// the car drives on the road the next request applies, and a car arriving after it parks in the
/// new layout's place.
#[test]
fn a_level_change_waits_for_every_car_of_the_lot() {
    let (mut core, houses) = houses(HOUSE_LEFT);
    let with_place = |core: &SimCore| -> Vec<u64> {
        (houses.iter().copied())
            .filter(|&h| !core.parking.building_places(h).is_empty())
            .collect()
    };
    let at_home = with_place(&core);
    let door_of = |core: &SimCore, house| {
        core.allocator.entrances[index_of(core, house).unwrap()].door_pos
    };
    // one whose place a change moves, back again for the trip to change it, and the farthest other
    let a = *(at_home.iter())
        .find(|&&h| {
            let before = lot(&core, h).3;
            let applied = change(&mut core, h);
            let moved = lot(&core, h).3 != before;
            eprintln!("BUILD-09 house {h:#x}: {applied:?}, place moved {moved}");
            applied == Some(true) && change(&mut core, h) == Some(true) && moved
        })
        .expect("a house whose place moves");
    let b = (at_home.iter().copied().filter(|&h| h != a))
        .max_by(|&x, &y| {
            let d = |h| door_of(&core, h).distance_to(door_of(&core, a));
            d(x).total_cmp(&d(y))
        })
        .unwrap();
    let door = door_of(&core, a);
    let place_a = core.parking.building_places(a)[0];
    let place_b = core.parking.building_places(b)[0];
    let car = parked(&mut core, place_a, [door.x, door.y]);
    core.demand.level_changes_lot_in_use = 0;
    let mut dropped = 0;
    let mut waits = |core: &mut SimCore, house, what: &str| {
        let before = lot(core, house);
        let level = core.allocator.buildings[index_of(core, house).unwrap()].level;
        let credits = |core: &SimCore| {
            let demand = &core.demand;
            [demand.upgrade_action_credit.residential, demand.downgrade_action_credit.residential]
        };
        let [up, down] = credits(core);
        if let Some(applied) = change(core, house) {
            assert!(!applied, "{what}");
            dropped += 1;
            // the plan's credit for the change comes back, so other homes get their turn
            let back = if level == 1 { [up + 1.0, down] } else { [up, down + 1.0] };
            assert_eq!(credits(core), back, "{what}: the pacing credit");
        }
        assert_eq!(core.demand.level_changes_lot_in_use, dropped, "{what}: counted");
        assert_eq!(lot(core, house), before, "{what}");
    };
    waits(&mut core, a, "parked");
    let id = drive(&mut core, car, (a, place_a), (b, place_b));
    let mut seen = Vec::new();
    let mut run = |core: &mut SimCore, id: usize, from, to, waits: &mut dyn FnMut(&mut SimCore, u64, &str)| {
        let mut applied = false;
        for _ in 0..20_000 {
            let phase = core.agents.parking_trip[id].phase;
            let new = seen.last() != Some(&phase);
            if new {
                seen.push(phase);
                waits(core, to, &format!("booked, {phase:?}"));
            }
            match phase {
                ParkingTripPhase::WalkToCar | ParkingTripPhase::PullOut if new => {
                    waits(core, from, &format!("leaving, {phase:?}"));
                }
                ParkingTripPhase::Drive if new => {
                    // the second house of the trip may have no form that fits
                    if let Some(now) = change(core, from) {
                        assert!(now, "the car has left the lot");
                        applied = true;
                    }
                }
                _ => {}
            }
            if core.agents.transit[id] == TRANSIT_IN_BUILDING && phase == ParkingTripPhase::None {
                return applied;
            }
            tick(core);
        }
        panic!("stuck: {:?}", core.agents.parking_trip[id]);
    };
    assert!(run(&mut core, id, a, b, &mut waits), "changed on the road");
    waits(&mut core, b, "arrived");
    // back to the first house, into the place of its new layout
    let new_place = core.parking.building_places(a)[0];
    assert_eq!(core.parking.vehicle_place(car), Some(place_b));
    core.parking.finish_outing(car, core.agents.handles.handle(id));
    let back = drive(&mut core, car, (b, place_b), (a, new_place));
    run(&mut core, back, b, a, &mut waits);
    assert_eq!(core.parking.vehicle_place(car), Some(new_place));
    for phase in [
        ParkingTripPhase::WalkToCar,
        ParkingTripPhase::PullOut,
        ParkingTripPhase::Drive,
        ParkingTripPhase::PullIn,
        ParkingTripPhase::WalkToDoor,
    ] {
        assert!(seen.contains(&phase), "{phase:?} in {seen:?}");
    }
    assert!(dropped > 6, "{dropped}");
}

// The houses whose change of level fits both ways, and two houses of one side of one street, the
// second farther along the sidewalk that leads from the first: the first of them such a house
// (`leaving`), or the second.
fn neighbours(core: &mut SimCore, houses: &[u64], leaving: bool) -> (Vec<u64>, (u64, u64)) {
    let fits: Vec<u64> = (houses.iter().copied())
        .filter(|&h| change(core, h) == Some(true) && change(core, h) == Some(true))
        .collect();
    let at: Vec<(u64, usize, f32)> = (houses.iter())
        .map(|&h| {
            let e = &core.allocator.entrances[index_of(core, h).unwrap()];
            let lane = &core.transit_network.lane_system.lanes[e.foot_lane_fwd];
            let d = BuildingAllocator::project_point_to_polyline_s(&lane.geometry, e.curb_pos);
            (h, e.foot_lane_fwd, d)
        })
        .collect();
    for &(a, lane, from) in &at {
        for &(b, other, to) in &at {
            if lane == other
                && (15.0..80.0).contains(&(to - from))
                && fits.contains(if leaving { &a } else { &b })
            {
                return (fits, (a, b));
            }
        }
    }
    panic!("no two houses along one sidewalk: {at:?}, {fits:?}");
}

// A walk from house `a`'s door along the sidewalk to house `b`'s, `changes(core, tick, transit)`
// run before each tick: its positions, with the transit state they were reached in, its step's
// length and how far its own line of the sidewalk (`agent_lane_position`) lies from the two
// houses' kerb points, the farther of them as they stand at the end.
fn walk(
    core: &mut SimCore,
    (a, b): (u64, u64),
    mut changes: impl FnMut(&mut SimCore, usize, u8),
) -> (Vec<(Vector2, u8)>, f32, f32) {
    let (from, to) = (index_of(core, a).unwrap(), index_of(core, b).unwrap());
    let (out, into) = (core.allocator.entrances[from].clone(), core.allocator.entrances[to].clone());
    let lane_id = out.foot_lane_fwd;
    let lane = &core.transit_network.lane_system.lanes[lane_id];
    let at = |p| BuildingAllocator::project_point_to_polyline_s(&lane.geometry, p);
    let edge = core.region_graph.edge(lane.edge_id);
    let (first, last) = if lane.is_fwd {
        (edge.start_node, edge.end_node)
    } else {
        (edge.end_node, edge.start_node)
    };
    let (attach_d, detach_d) = (at(out.curb_pos), at(into.curb_pos));
    let id = core.agents.spawn_housed_agent(from, out.door_pos.x, out.door_pos.y);
    let agents = &mut core.agents;
    agents.transit_mode[id] = MODE_WALK;
    agents.access_flags[id] = ACCESS_PLAN_VALID;
    agents.transit[id] = TRANSIT_ACCESS_EGRESS;
    agents.current_building[id] = from;
    agents.target_building[id] = to;
    agents.planned_attach_lane_id[id] = lane_id as u32;
    agents.planned_attach_lane_d[id] = attach_d;
    agents.planned_attach_node[id] = last;
    agents.planned_detach_lane_id[id] = lane_id as u32;
    agents.planned_detach_lane_d[id] = detach_d;
    agents.planned_detach_node[id] = first;
    let step = walker_speed(agents.schedule_seed[id]) * DELTA_S;
    let mut path = vec![(out.door_pos, TRANSIT_ACCESS_EGRESS)];
    for n in 0..5_000 {
        let transit = core.agents.transit[id];
        changes(core, n, transit);
        tick(core);
        path.push((
            Vector2::new(core.agents.pos_x[id], core.agents.pos_y[id]),
            core.agents.transit[id],
        ));
        if core.agents.transit[id] == TRANSIT_IN_BUILDING {
            assert_eq!(core.agents.current_building[id], to, "at the door it was bound for");
            let lane = &core.transit_network.lane_system.lanes[lane_id];
            let aside = |i: usize| {
                let curb = core.allocator.entrances[i].curb_pos;
                let d = BuildingAllocator::project_point_to_polyline_s(&lane.geometry, curb);
                let line = agent_lane_position(lane, d, Some(id)).unwrap();
                curb.distance_to(Vector2::new(line.x, line.z))
            };
            let side = aside(from).max(aside(to));
            return (path, step, side);
        }
    }
    panic!("the walker is stuck at {:?}", path.last());
}

/// Rule W: a house of a walk changes level at one tick of it, every third tick tried, so its
/// door moves while the walker crosses the lot it leaves, joins the sidewalk, leaves it and
/// crosses the lot it is bound for. The walker arrives, and no tick moves it farther than its
/// step, but for the sideways step from a kerb point onto its own line of the sidewalk or back,
/// which a walk past houses that stand takes too.
#[test]
fn a_walker_never_jumps_when_a_level_change_moves_its_door() {
    let (mut core, houses) = houses(HOUSE_LEFT);
    // each tick's distance less what it may be
    let over = |(path, step, side): &(Vec<(Vector2, u8)>, f32, f32)| {
        (path.windows(2))
            .map(|w| {
                let sidewalk = w.iter().any(|at| at.1 == TRANSIT_NETWORK);
                let may = if sidewalk { step + side } else { *step };
                (w[0].0.distance_to(w[1].0) - may, w[0], w[1])
            })
            .max_by(|x, y| x.0.total_cmp(&y.0))
            .unwrap()
    };
    let mut in_state = [0usize; 256];
    for leaving in [true, false] {
        let (_, pair) = neighbours(&mut core, &houses, leaving);
        let house = if leaving { pair.0 } else { pair.1 };
        let still = walk(&mut core, pair, |_, _, _| {});
        let ticks = still.0.len();
        let mut worst = over(&still);
        eprintln!("BUILD-09 walk, leaving {leaving}, unmoved: {ticks} ticks, over {worst:?}");
        for when in (0..ticks - 1).step_by(3) {
            let moved = walk(&mut core, pair, |core, n, transit| {
                if n == when {
                    let index = index_of(core, house).unwrap();
                    let door = core.allocator.entrances[index].door_pos;
                    assert_eq!(change(core, house), Some(true), "nobody's car on the lot");
                    if core.allocator.entrances[index].door_pos.distance_to(door) > 0.5 {
                        in_state[usize::from(transit)] += 1;
                    }
                }
            });
            let this = over(&moved);
            assert!(this.0 <= 0.06, "leaving {leaving}, moved at {when}: {this:?} over");
            if this.0 > worst.0 {
                worst = this;
            }
        }
        eprintln!("BUILD-09 walk, leaving {leaving}, moved: over {worst:?}");
    }
    eprintln!("BUILD-09 doors moved by state: {:?}", &in_state[..6]);
    for state in [TRANSIT_ACCESS_EGRESS, TRANSIT_NETWORK, TRANSIT_ACCESS_INGRESS] {
        assert!(in_state[usize::from(state)] > 0, "a door moved in state {state}");
    }
}

/// A door a level change leaves in place changes no walk: a walk whose two houses change to their
/// true twins on the way is, tick for tick and bit for bit, the walk past houses that stand.
#[test]
fn a_door_that_has_not_moved_keeps_every_walk_to_the_bit() {
    let run = |changing: bool| {
        let (mut core, houses) = houses(HOUSE);
        let (fits, pair) = neighbours(&mut core, &houses, true);
        assert!(fits.contains(&pair.1));
        let (path, ..) = walk(&mut core, pair, |core, n, _| {
            if changing && n % 23 == 11 {
                assert_eq!(change(core, pair.0), Some(true));
                assert_eq!(change(core, pair.1), Some(true));
            }
        });
        path.into_iter()
            .map(|(p, transit)| (p.x.to_bits(), p.y.to_bits(), transit))
            .collect::<Vec<_>>()
    };
    let still = run(false);
    assert!(still.len() > 100);
    assert_eq!(run(true), still);
}
