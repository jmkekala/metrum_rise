// SPDX-License-Identifier: GPL-3.0-or-later

//! `PARK-56`: a place on a building's lot is taken only for a trip to that building; kerb places
//! and parking lots stay open to all. Every choice reads the door's list, so the lists carry the
//! rule, and the wider arrival search beyond them keeps it too. `PARCEL-105`: the workers a
//! factory's own few places do not hold park at its street's kerb.

use super::*;
use crate::simulation::core::handles::Handle;
use crate::simulation::economy::agents::{ACTIVITY_WORK, AgentHandle, TRANSIT_IN_BUILDING};
use crate::simulation::network::graph::RoadParking;
use crate::simulation::parking::{ParkingTripPhase, Place, PlaceSource, Vehicle};

const BOTH: RoadParking = RoadParking {
    left: true,
    right: true,
};

// The small lot's asset as an ordinary building of its own, with its twelve bays or none: a
// `home` with household capacity, or a business.
fn register_building(c: &mut SimCore, name: &str, home: bool, bays: bool) -> String {
    let lot = register_lot(c);
    let mut manifest = c.allocator.registry.get(&lot).unwrap().manifest.clone();
    manifest.asset_id = format!("building.test.{name}");
    if !bays {
        manifest
            .anchors
            .retain(|a| a.anchor_type != crate::assets::AnchorType::Parking);
    }
    let building = manifest.building.as_mut().unwrap();
    building.service_class = Some("government".into());
    building.household_capacity = Some(if home { 64 } else { 0 });
    let id = manifest.qualified_id("parking");
    c.allocator.registry.register("parking", manifest, String::new());
    id
}

// A street along z = 0 with `parking` and a building of each named asset at its x; the street's
// west end is a border. Buildings are numbered in order.
fn street(parking: RoadParking, half: f32, buildings: &[(&str, bool, bool, f32)]) -> SimCore {
    let mut c = SimCore::new(
        WorldConfig::new(2048.0, 1024.0, 16.0, 10.0).with_terrain_resolution(2.0),
    );
    c.treasury.balance = 10_000_000.0;
    commit_with(&mut c, (-half, 0.0), (half, 0.0), parking);
    for &(name, home, bays, x) in buildings {
        let id = if name == "lot" {
            register_lot(&mut c)
        } else {
            register_building(&mut c, name, home, bays)
        };
        c.place_service_building_internal(&id, x, -30.0)
            .unwrap_or_else(|error| panic!("{name} at {x}: {error:?}"));
    }
    c.publish_pending_building_site_changes();
    c
}

fn handle(c: &SimCore, building: usize) -> u64 {
    c.allocator.building_handles.handle(building).to_bits()
}

// Who hosts each place of `building`'s door's list: the building's index, or `None` at a kerb.
fn hosts(c: &SimCore, building: usize) -> Vec<Option<usize>> {
    let mut hosts: Vec<_> = c
        .parking
        .listed_sources(handle(c, building))
        .into_iter()
        .map(|source| match source {
            PlaceSource::Building { building, .. } => {
                c.allocator.building_handles.resolve(Handle::from_bits(building))
            }
            PlaceSource::Kerb { .. } => None,
            PlaceSource::Dock { .. } => panic!("a dock is no supply"),
        })
        .collect();
    hosts.sort_unstable();
    hosts.dedup();
    hosts
}

fn host_of(c: &SimCore, place: Handle<Place>) -> Option<usize> {
    let PlaceSource::Building { building, .. } = c.parking.source_of(place).expect("a place")
    else {
        return None;
    };
    c.allocator.building_handles.resolve(Handle::from_bits(building))
}

// Takes every free place of `building`'s list that `which` picks, by its host; the cars there.
fn fill(
    c: &mut SimCore,
    building: usize,
    which: impl Fn(Option<usize>) -> bool,
) -> Vec<Handle<Vehicle>> {
    let free: Vec<_> = c
        .parking
        .free_candidates(handle(c, building))
        .map(|candidate| candidate.place)
        .collect();
    let picked = free.into_iter().filter(|&place| which(host_of(c, place))).collect::<Vec<_>>();
    picked.into_iter().map(|place| c.parking.occupy_for_test(place)).collect()
}

#[test]
fn a_door_lists_its_own_places_the_lots_and_the_kerb_alone() {
    let mut c = street(BOTH, 300.0, &[
        ("home", true, true, -90.0),
        ("house", true, true, -30.0),
        ("shop", false, true, 30.0),
        ("lot", false, true, 90.0),
    ]);
    let kerb = None;
    assert_eq!(hosts(&c, 0), [kerb, Some(0), Some(3)]);
    assert_eq!(hosts(&c, 1), [kerb, Some(1), Some(3)]);
    assert_eq!(hosts(&c, 2), [kerb, Some(2), Some(3)]);
    assert_eq!(hosts(&c, 3), [kerb, Some(3)]);
    c.audit_every_parking_catchment();
    // The lot goes and comes back: a site edit's own update, not a rebuild, of the other doors.
    assert!(c.bulldoze_building(3));
    assert_eq!(hosts(&c, 0), [kerb, Some(0)]);
    c.audit_every_parking_catchment();
    let lot = register_lot(&mut c);
    c.place_service_building_internal(&lot, 90.0, -30.0).unwrap();
    // A new shop's places enter no other door's list.
    let factory = register_building(&mut c, "factory", false, true);
    c.place_service_building_internal(&factory, 150.0, -30.0).unwrap();
    c.publish_pending_building_site_changes();
    assert_eq!(hosts(&c, 0), [kerb, Some(0), Some(3)]);
    assert_eq!(hosts(&c, 4), [kerb, Some(3), Some(4)]);
    c.audit_every_parking_catchment();
    // A road edit's full rebuild, and a load's.
    commit_with(&mut c, (0.0, 0.0), (0.0, 200.0), BOTH);
    c.time.speed_multiplier = 0.0;
    for _ in 0..3 {
        c.step_frame(1.0 / 60.0);
    }
    assert_eq!(hosts(&c, 0), [kerb, Some(0), Some(3)]);
    let path = temp_save_path("parking-own-places");
    c.save_game_settled_at(path.to_str().unwrap(), None, 0).unwrap();
    let before: Vec<_> = (0..5).map(|b| c.parking.candidate_products(handle(&c, b))).collect();
    c.load_game_internal(path.to_str().unwrap()).unwrap();
    std::fs::remove_file(path).unwrap();
    let after: Vec<_> = (0..5).map(|b| c.parking.candidate_products(handle(&c, b))).collect();
    assert_eq!(before, after);
    c.audit_every_parking_catchment();
}

#[test]
fn a_replaced_building_changes_its_neighbours_lists() {
    // A parking lot makes way for a shop and the shop for a lot, on one site.
    let mut c = street(RoadParking::NONE, 300.0, &[
        ("home", true, true, -60.0),
        ("lot", false, true, 60.0),
    ]);
    assert_eq!(hosts(&c, 0), [Some(0), Some(1)]);
    assert!(c.bulldoze_building(1));
    let shop = register_building(&mut c, "shop", false, true);
    c.place_service_building_internal(&shop, 60.0, -30.0).unwrap();
    c.publish_pending_building_site_changes();
    assert_eq!(hosts(&c, 0), [Some(0)]);
    assert_eq!(hosts(&c, 1), [Some(1)]);
    c.audit_every_parking_catchment();
    assert!(c.bulldoze_building(1));
    let lot = register_lot(&mut c);
    c.place_service_building_internal(&lot, 60.0, -30.0).unwrap();
    c.publish_pending_building_site_changes();
    assert_eq!(hosts(&c, 0), [Some(0), Some(1)]);
    c.audit_every_parking_catchment();
}

#[test]
fn a_car_stands_at_its_own_home_and_else_at_the_open_places() {
    let mut c = street(BOTH, 300.0, &[
        ("home", true, true, -90.0),
        ("shop", false, true, -30.0),
        ("bare_home", true, false, 30.0),
        ("lot", false, true, 90.0),
    ]);
    let resident = c.debug_add_parking_commuter(0, 1).unwrap();
    let place = |c: &SimCore, agent: usize| {
        let car = c.agents.parking_trip[agent].vehicle;
        c.parking.vehicle_place(car).expect("parked")
    };
    assert_eq!(host_of(&c, place(&c, resident)), Some(0), "a resident at home");
    // A home without places: the kerb or the lot, though the shop's places are as near.
    let bare = c.debug_add_parking_commuter(2, 1).unwrap();
    assert!(matches!(host_of(&c, place(&c, bare)), None | Some(3)));
    fill(&mut c, 2, |host| host.is_none());
    let bare = c.debug_add_parking_commuter(2, 1).unwrap();
    assert_eq!(host_of(&c, place(&c, bare)), Some(3), "the kerb is full");
}

// Runs until `agent` is indoors at `building`.
fn until_inside(c: &mut SimCore, agent: AgentHandle, building: usize) {
    for _ in 0..40_000 {
        let i = c.agents.resolve_agent(agent).expect("alive");
        let a = &c.agents;
        if a.transit[i] == TRANSIT_IN_BUILDING
            && a.current_building[i] == building
            && a.parking_trip[i].phase == ParkingTripPhase::None
            && !a.parking_trip[i].ready
        {
            return;
        }
        crate::thread_pools::install(|| {
            c.agents.tick_with_parking(
                &c.allocator,
                &mut c.transit_network,
                &mut c.region_graph,
                0.1,
                &c.time,
                &mut c.parking,
            )
        });
        c.schedule_parking_retries();
        if c.agents.parking_trip[c.agents.resolve_agent(agent).unwrap()].retry_pending {
            c.run_slots_through_for_test(c.time.absolute_slot() + 1);
        }
    }
    panic!("never inside building {building}");
}

// A home and a workplace 900 m apart, a neighbour's business beside the workplace and, when
// `lot`, a parking lot beyond it; the commuter goes to work with the workplace's places all
// taken when `full`. Returns the place its car then holds.
fn commute(lot: bool, full: bool) -> (SimCore, usize, Handle<Place>) {
    let mut buildings = vec![
        ("home", true, true, -450.0),
        ("work", false, true, 330.0),
        ("neighbour", false, true, 390.0),
    ];
    if lot {
        buildings.push(("lot", false, true, 450.0));
    }
    let mut c = street(RoadParking::NONE, 600.0, &buildings);
    if full {
        fill(&mut c, 1, |host| host == Some(1));
    }
    let agent = c.debug_add_parking_commuter(0, 1).unwrap();
    c.agents.assign_work_building(agent, 1, 0);
    c.agents.release_departure(agent);
    c.agents.agents.planned_activity[agent] = ACTIVITY_WORK;
    let stable = c.agents.agent_handle(agent);
    until_inside(&mut c, stable, 1);
    let agent = c.agents.resolve_agent(stable).unwrap();
    let place = c.parking.vehicle_place(c.agents.parking_trip[agent].vehicle).expect("parked");
    (c, agent, place)
}

#[test]
fn a_worker_or_visitor_parks_at_the_door_it_visits() {
    let (c, _, place) = commute(true, false);
    assert_eq!(host_of(&c, place), Some(1));
}

#[test]
fn a_worker_whose_workplace_is_full_takes_the_lot_past_the_neighbours_free_places() {
    let (c, _, place) = commute(true, true);
    assert_eq!(host_of(&c, place), Some(3));
}

#[test]
fn a_worker_with_only_a_neighbours_places_free_walks() {
    let (c, _, place) = commute(false, true);
    assert_eq!(host_of(&c, place), Some(0), "the car stays at home");
}

// A factory of the frozen pack, its yard cut to four of its six places, on a generated plot
// beside a street with kerb places, a neighbour with places and a home 690 m away; six workers, one shift's crew, drive to
// work with the kerb's places all taken when `full`. Where each car stands once all are inside:
// the building hosting it, `None` at the kerb, and the factory's index.
fn a_shift_drives_to_a_factory_of_four_places(full: bool) -> (Vec<Option<usize>>, usize) {
    use crate::nodes::sim::core::street_scene::place_kind_at;
    use crate::assets::test_pack::test_pack_manifest;
    // the neighbour stands before the factory: its door lists the kerb the factory's site is in
    // reach of, which the audit of a site's edit reads
    let mut c = street(BOTH, 600.0, &[("home", true, true, -450.0), ("house", true, true, 340.0)]);
    let mut manifest = test_pack_manifest("building.industrial.machinery_factory_1");
    let mut places = 0;
    manifest.anchors.retain(|a| {
        places += usize::from(a.anchor_type == crate::assets::AnchorType::Parking);
        a.anchor_type != crate::assets::AnchorType::Parking || places <= 4
    });
    assert_eq!((places, manifest.car_places()), (6, 4));
    let id = manifest.qualified_id("test");
    c.allocator.registry.register("test", manifest, String::new());
    let factory = place_kind_at(&mut c, &id, 0, 240.0, 1.0, None).expect("a generated plot");
    assert!(c.allocator.buildings[factory].plot_choice.is_some());
    let own = c.parking.building_place_count(handle(&c, factory));
    assert_eq!(own, 4, "the plot's places are the workers' supply");
    if full {
        assert!(!fill(&mut c, factory, |host| host.is_none()).is_empty());
    }
    let workers: Vec<_> = (0..6)
        .map(|_| {
            let agent = c.debug_add_parking_commuter(0, factory).unwrap();
            c.agents.assign_work_building(agent, factory, 0);
            c.agents.release_departure(agent);
            c.agents.agents.planned_activity[agent] = ACTIVITY_WORK;
            c.agents.agent_handle(agent)
        })
        .collect();
    for &worker in &workers {
        until_inside(&mut c, worker, factory);
    }
    let hosts = (workers.iter())
        .map(|&worker| {
            let agent = c.agents.resolve_agent(worker).unwrap();
            let car = c.agents.parking_trip[agent].vehicle;
            host_of(&c, c.parking.vehicle_place(car).expect("parked"))
        })
        .collect();
    (hosts, factory)
}

#[test]
fn a_factorys_workers_past_its_own_places_park_at_the_kerb() {
    let (hosts, factory) = a_shift_drives_to_a_factory_of_four_places(false);
    let at = |host| hosts.iter().filter(|&&h| h == host).count();
    assert_eq!((at(Some(factory)), at(None)), (4, 2), "{hosts:?}");
}

#[test]
fn a_factorys_workers_past_its_own_places_leave_the_car_at_home_beside_a_full_kerb() {
    let (hosts, factory) = a_shift_drives_to_a_factory_of_four_places(true);
    let at = |host| hosts.iter().filter(|&&h| h == host).count();
    assert_eq!((at(Some(factory)), at(Some(0))), (4, 2), "{hosts:?}");
}

#[test]
fn a_car_with_only_other_buildings_places_in_reach_waits_off_the_map_for_an_open_one() {
    let mut c = street(RoadParking::NONE, 600.0, &[
        ("bare_home", true, false, -60.0),
        ("house", true, true, 0.0),
        ("shop", false, true, 60.0),
    ]);
    assert!(hosts(&c, 0).is_empty());
    let resident = c.debug_add_parking_commuter(0, 0).unwrap();
    let car = c.agents.parking_trip[resident].vehicle;
    assert_eq!(c.parking.counts(), (24, 1, 1), "stored beside 24 free places");
    let border = if c.allocator.entrances[0].side == -1 {
        c.region_graph.edge(0).start_node
    } else {
        c.region_graph.edge(0).end_node
    };
    c.set_border_connection_internal(border as i32);
    c.transit_network.settle_cch();
    // Every place of the lot is taken as it opens, then one is given back.
    let lot = register_lot(&mut c);
    c.place_service_building_internal(&lot, 120.0, -30.0).unwrap();
    c.publish_pending_building_site_changes();
    let last = c.parking.first_free_candidate(handle(&c, 0)).expect("the lot's").place;
    assert_eq!(host_of(&c, last), Some(3));
    let cars = fill(&mut c, 0, |_| true);
    let arrivals = |c: &mut SimCore| {
        c.logistics.prepare_parking_borders(&c.transit_network, &c.region_graph);
        for key in [(-1, -1), (0, -1)] {
            c.run_stored_parking_arrivals(key, c.time.absolute_slot());
        }
    };
    arrivals(&mut c);
    assert_eq!(c.agents.len(), 1, "no open place: nobody brings the car");
    c.parking.release(cars[0]);
    arrivals(&mut c);
    assert_eq!(c.agents.len(), 2, "its delivery sets out");
    for _ in 0..12_000 {
        if c.parking.vehicle_place(car).is_some() {
            break;
        }
        c.agents.tick_with_parking(
            &c.allocator,
            &mut c.transit_network,
            &mut c.region_graph,
            0.1,
            &c.time,
            &mut c.parking,
        );
        c.agents.remove_completed_parking_deliveries();
    }
    assert_eq!(c.parking.vehicle_place(car), Some(last));
}

#[test]
fn the_wider_arrival_search_passes_other_buildings_places() {
    // Past the home's 400 m walk: a shop's places, then a parking lot's.
    let c = street(RoadParking::NONE, 1000.0, &[
        ("bare_home", true, false, -300.0),
        ("shop", false, true, 200.0),
        ("lot", false, true, 300.0),
    ]);
    let at = [c.allocator.buildings[0].center_x, c.allocator.buildings[0].center_y];
    let hosts = |home| {
        let (places, count) = c.parking.nearest_free_places(at, home, &c.allocator);
        assert!(count > 0);
        places[..count].iter().map(|&p| host_of(&c, p)).collect::<Vec<_>>()
    };
    let own = hosts(Some(handle(&c, 0)));
    assert!(own.iter().all(|&host| host == Some(2)), "{own:?}");
    // A drop-off car only stops, so any place in reach does.
    assert_eq!(hosts(None)[0], Some(1));
}
