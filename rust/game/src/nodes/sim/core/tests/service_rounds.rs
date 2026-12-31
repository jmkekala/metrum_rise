// SPDX-License-Identifier: GPL-3.0-or-later

//! The garbage trucks' and street sweepers' rounds in a small town (`TRAFFIC-61`).

use std::collections::{BTreeMap, HashMap, HashSet};

use godot::prelude::Vector2;

use super::super::service_rounds::{Doing, Duty, SavedRounds};
use super::super::street_scene::{add_street, place_explicit};
use super::SimCore;
use super::service_rounds_fixtures::{DEPOT, STATION, put, town};
use crate::simulation::buildings::bin_fill::FilledBin;
use crate::simulation::core::scheduler::SLOTS_PER_DAY;
use crate::simulation::economy::agents::{SWEEPER_SPEED_MS, TRANSIT_NETWORK, VEHICLE_GARBAGE_TRUCK};
use crate::simulation::parking::ParkingTripPhase;
use crate::simulation::zoning::ZoneType;

fn trucks(core: &SimCore) -> Vec<usize> {
    (0..core.agents.len()).filter(|&i| core.agents.vehicle_type[i] == VEHICLE_GARBAGE_TRUCK).collect()
}

fn full_bins(core: &SimCore, i: usize) -> usize {
    core.stored_bins(core.building_key(i)).iter().filter(|bin| FilledBin::is_ready(bin)).count()
}

// The station's yard under another name, `test:docked`: a building with docks and no vehicles.
fn add_docked(core: &mut SimCore) {
    let entry = core.allocator.registry.get(STATION).unwrap();
    let (mut manifest, dir) = (entry.manifest.clone(), entry.asset_dir.clone());
    manifest.asset_id = "docked".into();
    core.allocator.registry.register("test", manifest, dir);
    core.refresh_after_asset_registry();
}

// Along a street with junctions the preview refuses exactly what the click refuses.
#[test]
fn a_preview_near_a_junction_says_what_the_click_does() {
    let mut core = town();
    let mut answers = BTreeMap::new();
    for asset in [STATION, DEPOT] {
        for (k, z) in (0..100).flat_map(|k| [(k, -180.0), (k, -90.0)]) {
            let at = Vector2::new(-200.0 + 4.0 * k as f32, z);
            core.adopt_book_and_seal_take();
            let shown = core
                .get_service_building_placement_preview_internal(asset, at.x, at.y)
                .map(|hover| hover.preview.rejection.map(|r| format!("{r:?}")))
                .unwrap_or_else(|refused| Some(format!("{refused:?}")));
            let built = place_explicit(&mut core, asset, at);
            assert_eq!(shown, built.as_ref().err().cloned(), "{asset} at {at}");
            *answers.entry(shown).or_insert(0) += 1;
            if let Ok(index) = built {
                assert!(core.bulldoze_building(index));
            }
        }
    }
    assert!(answers.len() > 1 && answers.contains_key(&None), "some are refused, some not: {answers:?}");
}

// From the evening to the next morning: by day the four sweepers stand in their bays, where a click
// finds them, at night all are out on several streets at their own pace, off the
// lane where they turn in at a kerb, and at six they are home.
#[test]
fn sweepers_are_out_at_night_alone_and_home_by_morning() {
    let mut core = town();
    let depot = put(&mut core, DEPOT, 165.0);
    add_docked(&mut core);
    for z in [-180.0, -60.0, 60.0] {
        put(&mut core, "test:docked", z);
    }
    core.time.minute_of_day = 19 * 60;
    core.time.speed_multiplier = 1.0;
    let buildings = 0..core.allocator.buildings.len();
    // `CIV-10`: the streets were built now.
    core.serve_new_streets();
    assert!(buildings.clone().all(|b| core.street_unswept_min(b) == 0));
    let docks = core.parking.building_docks(core.building_key(depot) as u64).count();
    assert_eq!(docks, 4, "the depot's bays");
    let mut squares: HashMap<u32, HashSet<(i32, i32)>> = HashMap::new();
    // How long each has been on the lane: one joins it as every car does, at the yard's pace.
    let mut since: HashMap<u32, u32> = HashMap::new();
    let (mut by_day, mut kerbs) = (0, 0);
    while core.time.minute_of_day != 8 * 60 {
        core.step_frame(0.05);
        let hour = core.time.minute_of_day / 60;
        let night = !(6..21).contains(&hour);
        for v in core.seen_services().collect::<Vec<_>>() {
            assert_eq!((v.duty, v.works), (Duty::Sweep, false));
            let frames = since.entry(v.id).or_default();
            *frames = if v.on_lane { *frames + 1 } else { 0 };
            assert!(*frames < 40 || v.speed <= SWEEPER_SPEED_MS + 0.001, "{} m/s", v.speed);
            let card = core.service_closer(v.id).unwrap();
            if v.on_lane {
                assert!(night, "sweeper {} is on the road at {hour}", v.id);
                // It has its bay as soon as it turns in at the gate, with its rear on the lane.
                let gate = core.allocator.entrances[depot].curb_pos;
                let turns_in = card.doing == Doing::AtBase
                    && gate.distance_to(Vector2::new(v.at.x, v.at.z)) < 30.0;
                assert!(turns_in || matches!(card.doing, Doing::Round | Doing::Home), "{:?}", card.doing);
                let square = ((v.at.x / 60.0).round() as i32, (v.at.z / 60.0).round() as i32);
                squares.entry(v.id).or_default().insert(square);
            } else if !night {
                assert_eq!((card.doing, card.render_id, card.place), (Doing::AtBase, -1, Some(depot)));
                assert_eq!(core.service_near(Vector2::new(v.at.x, v.at.z), 1.0).unwrap().0, v.id);
                by_day += 1;
            } else if card.doing == Doing::Round {
                let gate = core.allocator.entrances[depot].curb_pos;
                kerbs += usize::from(gate.distance_to(Vector2::new(v.at.x, v.at.z)) > 60.0);
            }
        }
    }
    assert!(by_day > 0 && kerbs > 0, "{by_day} by day, {kerbs} at kerbs");
    assert_eq!(squares.len(), 4, "all were out");
    for (id, squares) in &squares {
        assert!(squares.len() >= 8, "sweeper {id} saw only {} places", squares.len());
    }
    // Every street with a building was served in the night, and counts from then on until the
    // record forgets it after seven days. A gravel road shows no dirt.
    let unswept = |core: &SimCore| buildings.clone().map(|b| core.street_unswept_min(b)).collect::<Vec<_>>();
    let morning = unswept(&core);
    assert!(morning.iter().all(|&minutes| (120..=11 * 60).contains(&minutes)), "{morning:?}");
    core.time.day_index += 6;
    assert_eq!(unswept(&core), morning.iter().map(|m| m + 6 * 1_440).collect::<Vec<_>>());
    core.time.day_index += 1;
    core.forget_streets();
    assert!(unswept(&core).iter().all(|&minutes| minutes == u32::MAX));
    let street = core.allocator.entrances[depot].edge_idx;
    core.region_graph.edge_mut(street).gravel = true;
    assert_eq!(core.street_unswept_min(depot), 0);
    core.time.day_index -= 7;
    assert!(core.service_near(Vector2::new(0.0, 480.0), 3.0).is_none());
    assert!(core.service_closer(9_999).is_none());
}

// `CIV-10`: a street counts as swept when it is built. A new road does that for itself and for the
// two halves of the street it splits, and leaves the other streets what they were, those rebuilt
// beside it and those never swept among them.
#[test]
fn a_new_street_counts_as_swept_and_keeps_the_others_times() {
    const DAY: u32 = 1_440;
    let mut core = town();
    let build = |core: &mut SimCore, x: f32, z: f32| {
        place_explicit(core, DEPOT, Vector2::new(x, z)).unwrap_or_else(|why| panic!("{x} {z}: {why}"))
    };
    let [west, east] = [-130.0, 100.0].map(|x| build(&mut core, x, 165.0));
    let unswept = |core: &SimCore, b: usize| core.street_unswept_min(b);
    // A paused frame notes them.
    core.step_frame(0.05);
    assert_eq!([west, east].map(|b| unswept(&core, b)), [0, 0]);
    core.time.day_index += 3;
    core.step_frame(0.05);
    assert_eq!([west, east].map(|b| unswept(&core, b)), [3 * DAY, 3 * DAY]);

    let at = Vector2::new;
    add_street(&mut core, &[at(-60.0, 120.0), at(-60.0, 300.0)]).unwrap();
    add_street(&mut core, &[at(-60.0, 300.0), at(240.0, 300.0)]).unwrap();
    core.step_frame(0.05);
    let new = build(&mut core, 100.0, 345.0);
    assert_eq!([west, east, new].map(|b| unswept(&core, b)), [0, 3 * DAY, 0]);
    core.time.day_index += 3;
    core.step_frame(0.05);
    assert_eq!([west, east, new].map(|b| unswept(&core, b)), [3 * DAY, 6 * DAY, 3 * DAY]);

    // Long after, with every street forgotten, another split.
    core.time.day_index += 7;
    core.forget_streets();
    assert_eq!([west, east, new].map(|b| unswept(&core, b)), [u32::MAX; 3]);
    add_street(&mut core, &[at(-60.0, 210.0), at(20.0, 210.0)]).unwrap();
    core.step_frame(0.05);
    assert_eq!([west, east, new].map(|b| unswept(&core, b)), [u32::MAX; 3]);
}

// Two workplaces with full bins, one of them with a truck's gate and docks of its own, and a
// station: the trucks leave their bays, stand off the lane at each kerb and never at the other's
// dock, empty the bins, tip in their own bays and stay there.
#[test]
fn trucks_empty_bins_from_the_kerb_and_stay_in_their_bays() {
    let mut core = town();
    let station = put(&mut core, STATION, -180.0);
    let depot = put(&mut core, DEPOT, 165.0);
    add_docked(&mut core);
    let docked = put(&mut core, "test:docked", -60.0);
    for i in [depot, docked] {
        let building = &mut core.allocator.buildings[i];
        (building.zone_type, building.worker_count) = (ZoneType::Commercial, 40);
    }
    for slot in 0..4 * SLOTS_PER_DAY {
        core.throw_garbage_away(slot);
    }
    for i in [depot, docked] {
        core.allocator.buildings[i].worker_count = 0;
        assert!(full_bins(&core, i) > 0);
    }
    core.time.day_index += 2;
    core.time.speed_multiplier = 1.0;
    let gates = |core: &SimCore, i: usize| {
        core.parking.building_docks(core.building_key(i) as u64).count()
    };
    assert_eq!((gates(&core, station), gates(&core, docked)), (4, 4), "both have docks");
    let (mut stood, mut on_road, mut tipped) = (Vec::new(), false, 0);
    for _ in 0..20_000 {
        core.step_frame(0.05);
        let out = trucks(&core);
        for &i in &out {
            let (trip, at) = (&core.agents.parking_trip[i], &core.agents);
            on_road |= at.transit[i] == TRANSIT_NETWORK;
            if core.empties_bins(i) {
                assert_ne!(at.transit[i], TRANSIT_NETWORK, "it stands out of the lane");
                if !stood.contains(&trip.target) {
                    stood.push(trip.target);
                }
            }
            if trip.phase == ParkingTripPhase::AtDock {
                assert_eq!(trip.target as i64, core.building_key(station), "only its own base's");
                tipped += 1;
            }
        }
        if out.is_empty() && !stood.is_empty() && [depot, docked].iter().all(|&i| full_bins(&core, i) == 0) {
            break;
        }
    }
    assert!(on_road && tipped > 0);
    let mut both = [depot, docked].map(|i| core.building_key(i) as u64);
    both.sort_unstable();
    stood.sort_unstable();
    assert_eq!(stood, both, "each kerb once");
    assert_eq!(core.service_loads(Duty::Collect), [(0, true); 4]);
    // At home all are drawn in their bays, and a click finds them.
    core.show_changed_yards();
    for v in core.seen_services().filter(|v| v.duty == Duty::Collect).collect::<Vec<_>>() {
        assert!(!v.on_lane && !v.works);
        assert_eq!(core.service_near(Vector2::new(v.at.x, v.at.z), 1.0).unwrap().0, v.id);
    }
}

// From home, and from a kerb with nothing near, a truck goes to the nearest bins that are due, however
// long others have waited: two buildings near the station, and two on a street too far off to be near.
#[test]
fn a_truck_goes_to_the_nearest_bins_that_are_due() {
    let mut core = town();
    let at = Vector2::new;
    for street in [[at(240.0, 120.0), at(240.0, 460.0)], [at(240.0, 460.0), at(-240.0, 460.0)]] {
        add_street(&mut core, &street).unwrap();
    }
    core.precompute_road_mesh_data();
    let station = put(&mut core, STATION, -180.0);
    let near = put(&mut core, DEPOT, -60.0);
    let next = put(&mut core, DEPOT, 165.0);
    let [far, farthest] = [-150.0, 150.0].map(|x| place_explicit(&mut core, DEPOT, at(x, 500.0)).unwrap());
    let kerb = |i: usize| core.allocator.entrances[i].curb_pos;
    let offs = [near, next, far, farthest].map(|i| kerb(i).distance_to(kerb(station)));
    assert!(offs.is_sorted() && offs[1] < 512.0 && offs[2] > 512.0, "{offs:?}");
    // The farther ones have waited longest.
    for i in [farthest, far, next, near] {
        let building = &mut core.allocator.buildings[i];
        (building.zone_type, building.worker_count) = (ZoneType::Commercial, 40);
        for slot in 0..4 * SLOTS_PER_DAY {
            core.throw_garbage_away(slot);
        }
        assert!(full_bins(&core, i) > 0);
        core.time.day_index += 1;
    }
    core.time.speed_multiplier = 1.0;
    // The routes and the docks are ready after some frames.
    for _ in 0..40 {
        core.step_frame(0.05);
    }
    core.send_services();
    // The four trucks set out for one each, the nearest first.
    let sent: Vec<_> = (core.seen_services().filter(|v| v.duty == Duty::Collect))
        .map(|v| core.service_closer(v.id).unwrap().place.unwrap())
        .collect();
    assert_eq!(sent, [near, next, far, farthest]);
    // From the kerb of the nearest one, with the other near one served, the two far ones are left.
    for i in [far, farthest] {
        core.rounds.sought.remove(&core.building_key(i));
    }
    assert_eq!(core.pick_stop(0), Some(far));
}

// A truck whose next stop is pulled down goes home, and one whose station goes is gone with it.
#[test]
fn a_removed_building_takes_the_trucks_bound_for_it_off_the_road() {
    let mut core = town();
    let station = put(&mut core, STATION, -180.0);
    let depot = put(&mut core, DEPOT, 165.0);
    core.allocator.buildings[depot].zone_type = ZoneType::Commercial;
    core.allocator.buildings[depot].worker_count = 40;
    for slot in 0..4 * SLOTS_PER_DAY {
        core.throw_garbage_away(slot);
    }
    core.time.day_index += 2;
    core.time.speed_multiplier = 1.0;
    // The routes and the docks are ready after some frames.
    for _ in 0..40 {
        core.step_frame(0.05);
    }
    core.send_services();
    assert_eq!(trucks(&core).len(), 1, "one building, one truck");
    let key = core.building_key(station);
    assert!(core.bulldoze_building(depot));
    assert_eq!((trucks(&core).len(), core.service_loads(Duty::Collect)), (0, vec![(0, true); 4]));
    // A station that was saved with fewer trucks than its asset has bays has the others an hour later.
    let mut saved: serde_json::Value = serde_json::from_str(&core.saved_services().unwrap()).unwrap();
    saved["vehicles"].as_array_mut().unwrap().truncate(2);
    core.adopt_loaded_services(SavedRounds::read(&saved.to_string()).unwrap());
    assert_eq!(core.service_loads(Duty::Collect).len(), 2);
    core.send_services();
    let trucks: Vec<_> = core.seen_services().map(|v| v.at).collect();
    assert_eq!(trucks.len(), 4);
    assert!((1..4).all(|k| trucks[..k].iter().all(|at| at.distance_to(trucks[k]) > 3.0)), "{trucks:?}");
    let station = core.allocator.building_handles
        .resolve(crate::simulation::core::handles::Handle::from_bits(key as u64)).unwrap();
    assert!(core.bulldoze_building(station));
    core.send_services();
    assert_eq!(core.seen_services().count(), 0, "neither base has vehicles left");
}
