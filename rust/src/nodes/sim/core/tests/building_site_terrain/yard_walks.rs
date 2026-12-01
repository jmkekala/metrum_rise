// SPDX-License-Identifier: GPL-3.0-or-later

//! Walkers from parked cars cross the yard (`PARK-40` round W3), on round L2's setback factory
//! (`machinery_factory_1_setback`, its bays at the back of the yard) and the kinds of the
//! `TERRAIN-82` hillside street: a worker walks from the factory's door across the yard to its
//! car, drives it to another of the factory's bays, and walks back across the yard to the door,
//! through the parking phase's own commit. On the yard it stays within 5 cm of the site's
//! paving (but the door's own link out of its part), walks what was quoted, continues tick for
//! tick from a save made in the middle of the walk, and is never stuck when the asset is
//! reloaded under it.

use super::hillside_kinds::{hillside_street, place_kind, register_kinds};
use super::setback_ramps::{polygon_distance, register_setback_kinds};
use super::*;
use crate::config::AGENT_WALK_SPEED_MS;
use crate::simulation::core::handles::Handle;
use crate::simulation::economy::agents::{TRANSIT_ACCESS_INGRESS, TRANSIT_IN_BUILDING};
use crate::simulation::parking::{ParkingTrip, ParkingTripPhase, Place};
use crate::simulation::zoning::profiles::ZoneDensity;

const FACTORY: &str = "machinery_factory_1_setback";
const DELTA_S: f32 = 0.1;
// The paving bar.
const OFF_PAVING_M: f32 = 0.05;

fn kind_on(kind: &str, climb: f32, side: f32) -> (SimCore, usize) {
    let mut core = hillside_street(climb, 0.0);
    let mut ids = register_setback_kinds(&mut core);
    ids.extend(register_kinds(&mut core));
    let asset = ids.iter().find(|id| id.ends_with(kind)).unwrap().clone();
    let idx = place_kind(&mut core, &asset, side).expect("the kind builds");
    (core, idx)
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

// Building `idx`'s places with a yard way, in source order.
fn yard_places(core: &SimCore, idx: usize) -> Vec<Handle<Place>> {
    let handle = core.allocator.building_handles.handle(idx).to_bits();
    core.parking
        .building_places(handle)
        .into_iter()
        .filter(|&p| core.parking.yard_metres(p, handle).is_some())
        .collect()
}

fn polyline_distance(p: Vector2, line: &[Vector2]) -> f32 {
    line.windows(2)
        .map(|w| {
            let ab = w[1] - w[0];
            let t = ((p - w[0]).dot(ab) / ab.length_squared().max(1e-12)).clamp(0.0, 1.0);
            p.distance_to(w[0] + ab * t)
        })
        .fold(f32::INFINITY, f32::min)
}

fn along(p: Vector2, line: &[Vector2]) -> f32 {
    let mut before = 0.0;
    let mut best = (f32::INFINITY, 0.0);
    for w in line.windows(2) {
        let ab = w[1] - w[0];
        let t = ((p - w[0]).dot(ab) / ab.length_squared().max(1e-12)).clamp(0.0, 1.0);
        let d = p.distance_to(w[0] + ab * t);
        if d < best.0 {
            best = (d, before + ab.length() * t);
        }
        before += ab.length();
    }
    best.1
}

// A worker of building `idx` in it, with a car parked in `from` and booked into `to`, set off on
// its walk to the car: the quote's seconds.
fn set_off(core: &mut SimCore, idx: usize, from: Handle<Place>, to: Handle<Place>) -> (usize, f32) {
    let door = core.allocator.entrances[idx].door_pos;
    let car = (1..)
        .map(|owner| {
            core.parking
                .assign_household(owner, ZoneDensity::Low, [door.x, door.y])
        })
        .find(|car| !car.is_none())
        .unwrap();
    assert!(core.parking.occupy(car, from));
    let id = core.agents.spawn_housed_agent(idx, door.x, door.y);
    let handle = core.agents.handles.handle(id);
    assert!(core.parking.reserve_trip(car, handle, to));
    core.agents.agents.parking_trip[id] = ParkingTrip {
        vehicle: car,
        source: from,
        destination: to,
        target: core.allocator.building_handles.handle(idx).to_bits(),
        phase: ParkingTripPhase::WalkToCar,
        ..Default::default()
    };
    let seconds = core
        .agents
        .start_parking_walk(
            id,
            idx,
            &core.parking,
            &core.allocator,
            &core.transit_network,
            &core.region_graph,
        )
        .expect("the walk to the car is planned");
    (id, seconds)
}

// One yard walk as walked: its phase, its positions (the start first) and its way.
struct YardLeg {
    phase: ParkingTripPhase,
    at: Vec<Vector2>,
    way: Vec<Vector2>,
}

// Runs worker `id` until it is back in its building with its trip ended; its yard walks.
fn run_trip(core: &mut SimCore, id: usize) -> Vec<YardLeg> {
    let mut legs: Vec<YardLeg> = Vec::new();
    let yard_way = |core: &SimCore| {
        crate::simulation::economy::agents::tick::yard_walk_path(&core.agents, id, &core.parking)
            .map(|path| path.as_slice().to_vec())
    };
    let mut current = yard_way(core).map(|way| YardLeg {
        phase: core.agents.parking_trip[id].phase,
        at: vec![Vector2::new(core.agents.pos_x[id], core.agents.pos_y[id])],
        way,
    });
    for _ in 0..20_000 {
        tick(core);
        let pos = Vector2::new(core.agents.pos_x[id], core.agents.pos_y[id]);
        let phase = core.agents.parking_trip[id].phase;
        match (&mut current, yard_way(core)) {
            (Some(leg), Some(_)) if leg.phase == phase => leg.at.push(pos),
            (_, way) => {
                if let Some(mut leg) = current.take() {
                    // The tick that ended the walk: at the bay, or in the building at its door.
                    leg.at.push(if leg.phase == ParkingTripPhase::WalkToDoor {
                        leg.way[leg.way.len() - 1]
                    } else {
                        pos
                    });
                    legs.push(leg);
                }
                current = way.map(|way| YardLeg {
                    phase,
                    at: vec![pos],
                    way,
                });
            }
        }
        if core.agents.transit[id] == TRANSIT_IN_BUILDING && phase == ParkingTripPhase::None {
            return legs;
        }
    }
    panic!(
        "worker {id} is stuck: {:?} transit {}",
        core.agents.parking_trip[id], core.agents.transit[id]
    );
}

// The worst distance off building `idx`'s paving of a yard leg's positions, but the door's own
// link (the way's last segment), and the leg's length as walked along its way.
fn measure(core: &SimCore, idx: usize, leg: &YardLeg) -> (f32, f32) {
    let paving: Vec<Vec<Vector2>> = core.allocator.building_sites[idx]
        .surfaces
        .iter()
        .map(|s| s.vertices_world.clone())
        .collect();
    let to_door = leg.phase == ParkingTripPhase::WalkToDoor;
    let n = leg.way.len();
    let link = if to_door {
        &leg.way[n - 2..]
    } else {
        &leg.way[..2]
    };
    let mut worst: f32 = 0.0;
    for &p in &leg.at {
        if polyline_distance(p, link) <= 0.05 {
            continue;
        }
        let off = paving
            .iter()
            .map(|polygon| polygon_distance(p, polygon))
            .fold(f32::INFINITY, f32::min);
        worst = worst.max(off);
    }
    let walked = along(leg.at[leg.at.len() - 1], &leg.way) - along(leg.at[0], &leg.way);
    (worst, walked)
}

// A kind whose places have no yard way walks every bay as before, bit for bit: the bay walk's
// quote is the network quote between the two entrances.
fn assert_unchanged(core: &SimCore, idx: usize, label: &str) {
    let handle = core.allocator.building_handles.handle(idx).to_bits();
    let door = &core.allocator.entrances[idx];
    let places = core.parking.building_places(handle);
    for &place in &places {
        let bay = core
            .parking
            .place_entrance(
                place,
                &core.allocator,
                &core.transit_network,
                &core.region_graph,
            )
            .unwrap();
        let count = std::sync::atomic::AtomicU32::new(0);
        for to_door in [true, false] {
            let walk = crate::simulation::economy::agents::tick::quote_bay_walk(
                place,
                &bay,
                idx,
                door,
                to_door,
                &core.parking,
                &core.allocator,
                &core.transit_network,
                &core.region_graph,
                &count,
                None,
            );
            let (from, to) = if to_door { (&bay, door) } else { (door, &bay) };
            let network = crate::simulation::economy::agents::tick::quote_parking_leg(
                crate::simulation::economy::agents::MODE_WALK,
                from,
                to,
                [0.0; 2],
                &core.transit_network,
                &core.region_graph,
                &count,
                None,
            );
            assert_eq!(walk.map(|q| q.bits()), network.map(|q| q.bits()), "{label}");
        }
    }
    eprintln!(
        "PARK-40 W3 {label}: no yard way, {} places walk as before",
        places.len()
    );
}

#[test]
fn a_worker_crosses_the_setback_factorys_yard_to_its_car_and_back() {
    let kinds = [
        FACTORY,
        "food_processing_factory_1_setback",
        "food_processing_factory_1",
        "pharmacy_1",
    ];
    for kind in kinds {
        for climb in [0.0, 0.12] {
            for side in [1.0, -1.0] {
                let label = format!("{kind} climb {:.0} % side {side:+}", climb * 100.0);
                let mut core = hillside_street(climb, 0.0);
                let mut ids = register_setback_kinds(&mut core);
                ids.extend(register_kinds(&mut core));
                let asset = ids.iter().find(|id| id.ends_with(kind)).unwrap().clone();
                let idx = match place_kind(&mut core, &asset, side) {
                    Ok(idx) => idx,
                    Err(error) => {
                        eprintln!("PARK-40 W3 {label}: does not build: {error}");
                        continue;
                    }
                };
                let places = yard_places(&core, idx);
                if places.is_empty() {
                    assert_unchanged(&core, idx, &label);
                    continue;
                }
                assert!(
                    places.len() >= 2,
                    "{label}: {} places with a yard way",
                    places.len()
                );
                let handle = core.allocator.building_handles.handle(idx).to_bits();
                let (from, to) = (places[0], places[places.len() - 1]);
                let metres =
                    |core: &SimCore, place| core.parking.yard_metres(place, handle).unwrap();
                let (from_m, to_m) = (metres(&core, from), metres(&core, to));
                // The walk a worker took before this round: the bay's straight line to its kerb
                // point, the sidewalk and the door's way from the street (round W2).
                let street_m = |core: &SimCore, place| {
                    let bay = core
                        .parking
                        .place_entrance(
                            place,
                            &core.allocator,
                            &core.transit_network,
                            &core.region_graph,
                        )
                        .unwrap();
                    crate::simulation::economy::agents::tick::quote_parking_leg(
                        crate::simulation::economy::agents::MODE_WALK,
                        &bay,
                        &core.allocator.entrances[idx],
                        [0.0; 2],
                        &core.transit_network,
                        &core.region_graph,
                        &std::sync::atomic::AtomicU32::new(0),
                        None,
                    )
                    .map_or(f32::NAN, |q| q.seconds() * AGENT_WALK_SPEED_MS)
                };
                eprintln!(
                    "PARK-40 W3 {label}: {} yard places; to the car {from_m:.2} m (by the street \
                 {:.2} m), to the door {to_m:.2} m (by the street {:.2} m)",
                    places.len(),
                    street_m(&core, from),
                    street_m(&core, to),
                );
                let (id, seconds) = set_off(&mut core, idx, from, to);
                assert_eq!(
                    seconds,
                    from_m / AGENT_WALK_SPEED_MS,
                    "{label}: the quote is the yard"
                );
                let legs = run_trip(&mut core, id);
                let phases: Vec<_> = legs.iter().map(|l| l.phase).collect();
                assert_eq!(
                    phases,
                    [ParkingTripPhase::WalkToCar, ParkingTripPhase::WalkToDoor],
                    "{label}"
                );
                for (leg, quoted) in legs.iter().zip([from_m, to_m]) {
                    let (worst, walked) = measure(&core, idx, leg);
                    eprintln!(
                        "PARK-40 W3 {label} {:?}: {} points, {} ticks, walked {walked:.3} m, \
                     quoted {quoted:.3} m, worst off the paving {worst:.4} m",
                        leg.phase,
                        leg.way.len(),
                        leg.at.len() - 1
                    );
                    assert!(
                        worst <= OFF_PAVING_M,
                        "{label} {:?}: {worst} m off",
                        leg.phase
                    );
                    // The bay's centre and the way's first point agree within rounding; a walker
                    // beside its car heads for the way's second point.
                    assert!(
                        (walked - quoted).abs() <= 0.05,
                        "{label} {:?}: {walked}",
                        leg.phase
                    );
                }
                assert_eq!(core.agents.current_building[id], idx, "{label}");
                assert_eq!(
                    core.parking
                        .vehicle_place(core.agents.parking_trip[id].vehicle),
                    Some(to)
                );
            }
        }
    }
}

#[test]
fn a_save_in_the_middle_of_a_yard_walk_continues_tick_for_tick() {
    let (mut core, idx) = kind_on(FACTORY, 0.07, 1.0);
    let places = yard_places(&core, idx);
    // A member of a household dropped off at one of the factory's places (`PARK-34`; a save
    // holds only real households' cars, and a drop-off holds none), on its walk across the yard
    // to the door.
    let bay = places[places.len() - 1];
    let at = core
        .parking
        .place_entrance(
            bay,
            &core.allocator,
            &core.transit_network,
            &core.region_graph,
        )
        .unwrap()
        .door_pos;
    let id = core.agents.spawn_housed_agent(idx, at.x, at.y);
    core.agents.agents.parking_trip[id] = ParkingTrip {
        destination: bay,
        target: core.allocator.building_handles.handle(idx).to_bits(),
        phase: ParkingTripPhase::WalkToDoor,
        drop_off: true,
        ..Default::default()
    };
    core.agents
        .start_parking_walk(
            id,
            idx,
            &core.parking,
            &core.allocator,
            &core.transit_network,
            &core.region_graph,
        )
        .expect("the walk to the door is planned");
    for _ in 0..40 {
        tick(&mut core);
    }
    assert_eq!(
        core.agents.transit[id], TRANSIT_ACCESS_INGRESS,
        "still crossing the yard"
    );
    let path = super::super::temp_save_path("park40_mid_yard");
    core.save_game_settled_at(path.to_str().unwrap(), None, 0)
        .expect("save");
    let mut loaded = test_core();
    register_setback_kinds(&mut loaded);
    register_kinds(&mut loaded);
    loaded.load_game_internal(path.to_str().unwrap()).unwrap();
    let _ = std::fs::remove_file(&path);
    for place in &places {
        let way = |core: &SimCore| {
            core.parking
                .yard_path(*place, true)
                .map(|p| p.as_slice().to_vec())
        };
        assert_eq!(way(&loaded), way(&core), "the yard way is derived at load");
    }
    let mut steps = 0;
    while core.agents.transit[id] == TRANSIT_ACCESS_INGRESS {
        tick(&mut core);
        tick(&mut loaded);
        assert_eq!(
            core.agents.pos_x[id].to_bits(),
            loaded.agents.pos_x[id].to_bits(),
            "step {steps}"
        );
        assert_eq!(
            core.agents.pos_y[id].to_bits(),
            loaded.agents.pos_y[id].to_bits(),
            "step {steps}"
        );
        assert_eq!(core.agents.transit[id], loaded.agents.transit[id]);
        steps += 1;
        assert!(steps < 5_000, "stuck");
    }
    assert!(steps > 10, "the save was made mid-walk");
    assert_eq!(
        core.agents.parking_trip[id].phase,
        loaded.agents.parking_trip[id].phase
    );
}

#[test]
fn an_asset_reload_under_a_yard_walker_leaves_none_stuck() {
    for to_door in [false, true] {
        let (mut core, idx) = kind_on(FACTORY, 0.0, 1.0);
        let places = yard_places(&core, idx);
        let (id, _) = set_off(&mut core, idx, places[0], places[places.len() - 1]);
        if to_door {
            // On to the walk back from the second bay.
            while core.agents.parking_trip[id].phase != ParkingTripPhase::WalkToDoor {
                tick(&mut core);
            }
        }
        for _ in 0..20 {
            tick(&mut core);
        }
        assert_eq!(
            core.agents.transit[id], TRANSIT_ACCESS_INGRESS,
            "{to_door}: on the yard"
        );
        // The asset reloaded without its yard paving: its places keep no yard way.
        let asset = core.allocator.buildings[idx].asset_id.clone();
        let entry = core.allocator.registry.get(&asset).unwrap().clone();
        let mut manifest = entry.manifest.clone();
        manifest.site_surfaces.clear();
        core.allocator
            .registry
            .register(&entry.pack_id, manifest, String::new());
        core.rebuild_building_entrances_internal();
        core.publish_parking_catchments(&[idx]);
        assert!(
            yard_places(&core, idx).is_empty(),
            "{to_door}: no yard way left"
        );
        let legs = run_trip(&mut core, id);
        eprintln!(
            "PARK-40 W3 reload {to_door}: the trip ended, {} yard legs after",
            legs.len()
        );
    }
}

// Which kinds' bays have a yard way, with walls (the hillside kinds, imported bounds) and as the
// test and benchmark cities register them (no imported bounds, `D3`).
#[test]
fn the_kinds_with_yard_ways() {
    let mut core = test_core();
    let mut ids = register_setback_kinds(&mut core);
    ids.extend(register_kinds(&mut core));
    let list = |core: &SimCore, ids: &[String], label: &str| {
        for id in ids {
            let entry = core.allocator.registry.get(id).unwrap();
            if entry.stop_ways.is_empty() {
                continue;
            }
            let lengths: Vec<String> = entry
                .stop_ways
                .iter()
                .map(|(anchor, way)| {
                    let m: f32 = way
                        .windows(2)
                        .map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]))
                        .sum();
                    format!("{anchor}:{m:.2}")
                })
                .collect();
            eprintln!(
                "PARK-40 W3 {label} {id}: {} stop ways {lengths:?}",
                entry.stop_ways.len()
            );
        }
    };
    list(&core, &ids, "kuopio");
    let mut fixture = test_core();
    crate::nodes::sim::core::scenario::install_fixture_assets(&mut fixture, false);
    let mut ids: Vec<String> = fixture
        .allocator
        .registry
        .qualified_ids()
        .map(str::to_owned)
        .collect();
    ids.sort_unstable();
    list(&fixture, &ids, "fixture");
}

// The point `t` of `line` along it (0 its start, 1 its end). O(points).
fn point_along(line: &[Vector2], t: f32) -> Vector2 {
    let total: f32 = line.windows(2).map(|w| w[0].distance_to(w[1])).sum();
    let mut left = total * t;
    for w in line.windows(2) {
        let leg = w[0].distance_to(w[1]);
        if left <= leg && leg > 0.0 {
            return w[0] + (w[1] - w[0]) * (left / leg);
        }
        left -= leg;
    }
    line[line.len() - 1]
}

// The stills of round W3: on the hillside street, level and climbing 8 %, the setback machinery
// factory with a walker on the yard walk of each of its six places, set along it at fractions
// from the bay to the door (members of households dropped off there, `PARK-34`: a save holds
// only real households' cars). A save per street and its camera views (`<scene>.views`, the
// capture's `name:cx,cz,eye,tx,tz,at;...` form).
#[test]
#[ignore = "manual fixture for PARK-40 W3's stills; requires METRUM_PW3_OUT"]
fn write_the_yard_walk_still_saves() {
    let out = std::env::var("METRUM_PW3_OUT").expect("METRUM_PW3_OUT is required");
    let out = std::path::Path::new(&out);
    std::fs::create_dir_all(out).unwrap();
    for climb in [0.0, 0.08] {
        let scene = format!("climb{:02}", (climb * 100.0f32).round() as u32);
        let mut core = hillside_street(climb, 0.0);
        let ids = register_setback_kinds(&mut core);
        let asset = ids.iter().find(|id| id.ends_with(FACTORY)).unwrap().clone();
        let idx = super::hillside_kinds::place_kind_at(&mut core, &asset, 0, -35.0, 1.0, None)
            .expect("the factory builds");
        let handle = core.allocator.building_handles.handle(idx).to_bits();
        let places = yard_places(&core, idx);
        for (k, &place) in places.iter().enumerate() {
            let way = core
                .parking
                .yard_path(place, true)
                .unwrap()
                .as_slice()
                .to_vec();
            let id = core.agents.spawn_housed_agent(idx, way[0].x, way[0].y);
            core.agents.agents.parking_trip[id] = ParkingTrip {
                destination: place,
                target: handle,
                phase: ParkingTripPhase::WalkToDoor,
                drop_off: true,
                ..Default::default()
            };
            core.agents
                .start_parking_walk(
                    id,
                    idx,
                    &core.parking,
                    &core.allocator,
                    &core.transit_network,
                    &core.region_graph,
                )
                .unwrap();
            let p = point_along(&way, 0.15 + 0.13 * k as f32);
            core.agents.pos_x[id] = p.x;
            core.agents.pos_y[id] = p.y;
        }
        let door = core.allocator.entrances[idx].door_pos;
        let bay = core
            .parking
            .yard_path(places[places.len() / 2], true)
            .unwrap()
            .as_slice()[0];
        let mid = (door + bay) * 0.5;
        let facing = core.allocator.buildings[idx].facing_dir;
        let across = Vector2::new(facing.y, -facing.x);
        let eye = mid + across * 16.0 + facing * 4.0;
        let high = mid + facing * 22.0;
        let views = [
            format!(
                "factory_yard:{:.2},{:.2},7,{:.2},{:.2},0.8",
                eye.x, eye.y, mid.x, mid.y
            ),
            format!(
                "factory_yard_high:{:.2},{:.2},18,{:.2},{:.2},0.5",
                high.x, high.y, mid.x, mid.y
            ),
        ];
        eprintln!(
            "PARK-40 W3 still {scene}: factory {idx}, {} walkers",
            places.len()
        );
        let path = out.join(format!("{scene}.sqlite"));
        core.save_game_settled_at(path.to_str().unwrap(), None, 0)
            .expect("the still street saves");
        std::fs::write(out.join(format!("{scene}.views")), views.join(";")).unwrap();
    }
}
