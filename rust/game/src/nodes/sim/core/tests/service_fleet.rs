// SPDX-License-Identifier: GPL-3.0-or-later

//! The service vehicles on the streets of a small town (`docs/traffic.md` "Service vehicles").

use std::collections::{HashMap, HashSet};

use godot::prelude::{Vector2, Vector3};

use super::super::service_rounds::{Doing, Duty};
use super::super::street_scene::place_explicit;
use crate::nodes::sim::render::lane_pose::sample_lane_pose;
use crate::nodes::sim::core::tests::SimCore;
use crate::simulation::economy::agents::{BodySource, RoadBody, VEHICLE_FREIGHT_DELIVERY, VEHICLE_FREIGHT_VAN};
use crate::simulation::network::lanes::LaneType;
use super::service_fleet_fixtures::{DEPOT, STATION, put, town};

// Along a street with junctions the preview refuses exactly what the click refuses.
#[test]
fn a_preview_near_a_junction_says_what_the_click_does() {
    let mut core = town();
    let mut answers = std::collections::BTreeMap::new();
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

#[test]
fn a_depot_has_two_sweepers_out_and_a_station_two_trucks_at_home() {
    let mut core = town();
    put(&mut core, DEPOT, 165.0);
    put(&mut core, STATION, -180.0);
    core.time.speed_multiplier = 1.0;
    let mut streets: HashMap<u32, HashSet<(i32, i32)>> = HashMap::new();
    for frame in 0..12_000 {
        core.step_frame(0.05);
        let seen: Vec<_> = core.seen_services().filter(|v| v.on_lane).collect();
        for (n, a) in seen.iter().enumerate() {
            let square = ((a.at.x / 60.0).round() as i32, (a.at.z / 60.0).round() as i32);
            streets.entry(a.id).or_default().insert(square);
            for b in &seen[n + 1..] {
                let apart = Vector2::new(a.at.x - b.at.x, a.at.z - b.at.z).length();
                assert!(apart > 1.9, "frame {frame}: {} and {} are {apart} m apart", a.id, b.id);
            }
        }
    }
    // A click on one finds it, and its card says something of each.
    let seen: Vec<_> = core.seen_services().map(|v| (v.id, v.at, v.on_lane)).collect();
    for (id, at, on_lane) in seen {
        let near = core.service_near(Vector2::new(at.x, at.z), 3.0).unwrap();
        assert!(near.0 == id && near.1 < 0.01);
        let card = core.service_closer(id).unwrap();
        assert!((0.0..=1.0).contains(&card.load));
        assert_eq!(card.doing == Doing::AtBase, !on_lane, "{id} {:?}", card.doing);
    }
    assert!(core.service_near(Vector2::new(0.0, 480.0), 3.0).is_none());
    assert!(core.service_closer(9_999).is_none());
    let duties: Vec<Duty> = core.seen_services().map(|v| v.duty).collect();
    assert_eq!(duties.iter().filter(|&&d| d == Duty::Sweep).count(), 2);
    assert_eq!(duties.iter().filter(|&&d| d == Duty::Collect).count(), 2);
    // Ten minutes take a sweeper at walking pace round some blocks.
    for (id, squares) in &streets {
        assert!(squares.len() >= 12, "vehicle {id} saw only {} places", squares.len());
    }
    // With no bins to empty the trucks never left their bays, where they are drawn.
    assert_eq!(streets.len(), 2);
    assert_eq!(core.truck_loads(), [(0, true); 2]);
}

#[test]
fn a_base_that_goes_takes_its_vehicles_along() {
    let mut core = town();
    let depot = put(&mut core, DEPOT, 165.0);
    core.time.speed_multiplier = 1.0;
    let first = (0..100).find(|_| {
        core.step_frame(0.05);
        core.seen_services().count() == 2
    });
    assert!(first.is_some_and(|frame| frame < 5));
    core.allocator.buildings[depot].asset_id = "gone".into();
    core.allocator.building_ref_revision += 1;
    core.step_frame(0.05);
    assert_eq!(core.seen_services().count(), 0);
}

// Half a sweeper's length.
const HALF_M: f32 = 2.31;

// How far apart two rectangles on the ground are along the axis that parts them most.
fn apart(a: &RoadBody, b: &RoadBody) -> f32 {
    let off = Vector2::new(b.pos.x - a.pos.x, b.pos.z - a.pos.z);
    let reach = |r: &RoadBody, way: Vector2| {
        r.dir.dot(way).abs() * r.half_length + r.dir.cross(way).abs() * r.half_width
    };
    [a.dir, a.dir.orthogonal(), b.dir, b.dir.orthogonal()].into_iter()
        .map(|way| off.dot(way).abs() - reach(a, way) - reach(b, way))
        .fold(f32::MIN, f32::max)
}

// The player stops well ahead of a sweeper (0) or right before its bumper (1), or drives on as it
// comes out beside them (2).
#[test]
fn a_sweeper_gets_past_the_player_or_goes_back_behind() {
    for case in 0..3 {
        let mut core = town();
        put(&mut core, DEPOT, 165.0);
        core.time.speed_multiplier = 1.0;
        let mut player: Option<RoadBody> = None;
        let (mut truck, mut waited, mut held) = (0, 0.0_f32, false);
        let (mut out, mut past, mut away) = (0.0_f32, false, false);
        for frame in 0..6_000 {
            core.step_frame(0.05);
            let Some(p) = &mut player else {
                let found = core.service_on_lane().into_iter()
                    .find(|&(_, _, d, left, speed)| d > 25.0 && left > 110.0 && speed > 2.8);
                let Some((id, lane, d, ..)) = found else { continue };
                let gap = if case == 1 { 0.0 } else { 26.0 };
                let lane = &core.transit_network.lane_system.lanes[lane];
                let (pos, way) = sample_lane_pose(lane, d + HALF_M + 2.3 + 1.2 + gap).unwrap();
                let body = RoadBody {
                    id: u32::MAX, pos, dir: Vector2::new(way.x, way.z).normalized(),
                    half_length: 2.3, half_width: 0.92, speed: 0.0, siren: false,
                };
                truck = id;
                core.agents.set_road_bodies(BodySource::Player, &[body]);
                player = Some(body);
                continue;
            };
            let v = core.seen_services().find(|v| v.id == truck).unwrap();
            let body = RoadBody {
                id: truck, pos: v.at, dir: v.dir, half_length: HALF_M, half_width: 0.93, speed: v.speed, siren: false,
            };
            let off = Vector2::new(v.at.x - p.pos.x, v.at.z - p.pos.z);
            let (ahead, side) = (off.dot(p.dir), p.dir.cross(off).abs());
            if let Some((_, s, heavy)) = core.driver_held_up() {
                (held, waited) = (heavy, waited.max(s));
            }
            if ahead.abs() < 25.0 {
                out = out.max(side);
                assert!(apart(&body, p) > 0.1, "{case}: {} m apart at {frame}", apart(&body, p));
            }
            past |= ahead > 7.5;
            if case == 2 && (away || side > 1.5) {
                away = true;
                p.speed = (p.speed + 0.1).min(8.0);
                let step = p.dir * p.speed * 0.05;
                p.pos += Vector3::new(step.x, 0.0, step.y);
                core.agents.set_road_bodies(BodySource::Player, &[*p]);
                if side < 0.05 && ahead < -8.0 {
                    break;
                }
            } else if past && side < 0.05 {
                break;
            }
            assert!(frame < 5_990, "{case}: never done: {ahead} ahead, {side} aside");
        }
        assert!(held && (1.0..12.0).contains(&waited), "{case}: honks after {waited}");
        assert!(out > if case == 2 { 1.5 } else { 3.3 }, "{case}: {out} m aside");
        assert_eq!(past, case != 2, "{case}");
    }
}

// The town with its two sweepers out.
fn two_sweepers() -> (SimCore, [u32; 2]) {
    let mut core = town();
    put(&mut core, DEPOT, 165.0);
    core.time.speed_multiplier = 1.0;
    for _ in 0..4_000 {
        core.step_frame(0.05);
        if let [a, b] = core.service_on_lane()[..] {
            return (core, [a.0, b.0]);
        }
    }
    panic!("the sweepers never came out");
}

// The road node nearest `at`, and the turns over it: the lane in, the turn and the lane out.
fn turns_at(core: &SimCore, at: Vector2) -> (u32, Vec<[usize; 3]>) {
    let ends = core.region_graph.edges().iter().filter(|e| !e.deleted).flat_map(|e| [e.start_node, e.end_node]);
    let off = |n: u32| {
        let p = core.region_graph.node(n).pos;
        Vector2::new(p.x, p.z).distance_to(at)
    };
    let node = ends.min_by(|&a, &b| off(a).total_cmp(&off(b))).unwrap();
    let system = &core.transit_network.lane_system;
    let turns = system.node_lanes[&(node as usize)].iter().copied()
        .filter(|&turn| system.lanes[turn].lane_type == LaneType::Vehicle)
        .filter_map(|turn| {
            let from = system.lanes.iter().position(|lane| lane.next_lanes.contains(&turn))?;
            Some([from, turn, system.lanes[turn].next_lanes[0]])
        });
    (node, turns.collect())
}

// `TRAFFIC-59`: two sweepers that come to one junction, on any two turns and any time apart,
// both drive on over it and never touch.
#[test]
fn two_sweepers_on_any_two_turns_of_a_junction_both_go() {
    let (mut core, [a, b]) = two_sweepers();
    let (_, turns) = turns_at(&core, Vector2::new(0.0, -120.0));
    assert!(turns.len() >= 12, "a crossroads: {}", turns.len());
    let length = |core: &SimCore, lane: usize| core.transit_network.lane_system.lanes[lane].length;
    let (mut stood, mut touched, mut cases) = (Vec::new(), Vec::new(), 0);
    for (k, &one) in turns.iter().enumerate() {
        for &two in turns.iter().skip(k + 1).filter(|two| two[0] != one[0]) {
            // By the step of the slowest and of the usual speed of the game.
            for (apart_m, dt) in (-8..=8).flat_map(|m| [(m, 0.1), (m, 0.533)]) {
                let lead = 1.5 * apart_m as f32;
                for (id, [from, turn, _], back) in [(a, one, lead.max(0.0)), (b, two, (-lead).max(0.0))] {
                    let d = length(&core, from) - 9.0 - back;
                    core.put_service(id, from, d, turn);
                }
                cases += 1;
                let (mut gone, mut near) = ([false; 2], f32::MAX);
                for _ in 0..(45.0 / dt) as u32 {
                    core.step_services(dt);
                    for (n, (id, way)) in [(a, one), (b, two)].into_iter().enumerate() {
                        gone[n] |= core.service_place(id).is_none_or(|(lane, d)| {
                            !way.contains(&lane) || (lane == way[2] && d > 8.0)
                        });
                    }
                    let rows: Vec<RoadBody> = (core.seen_services())
                        .map(|v| RoadBody {
                            id: v.id, pos: v.at, dir: v.dir, half_length: HALF_M, half_width: 0.93,
                            speed: v.speed, siren: false,
                        })
                        .collect();
                    near = near.min(apart(&rows[0], &rows[1]));
                    if gone == [true; 2] {
                        break;
                    }
                }
                if gone != [true; 2] {
                    stood.push((one, two, lead, dt, core.service_place(a), core.service_place(b)));
                }
                if near < 0.0 {
                    touched.push((one, two, lead, dt, near));
                }
            }
        }
    }
    assert!(
        stood.is_empty() && touched.is_empty(),
        "of {cases}: {} stand for good {:?}; {} touch {:?}",
        stood.len(), &stood[..stood.len().min(6)], touched.len(), &touched[..touched.len().min(6)],
    );
}

// `TRAFFIC-59`: a sweeper turns back at a road's end where cars, vans and lorries come in
// from beyond, at any time before and after, with the street before them free or held for a while:
// both go.
#[test]
fn a_sweeper_that_turns_back_and_one_that_comes_in_there_both_go() {
    let (mut core, [a, b]) = two_sweepers();
    let (node, turns) = turns_at(&core, Vector2::new(240.0, -120.0));
    let &[[from, turn, out]] = &turns[..] else { panic!("a road's end: {turns:?}") };
    let lanes = &core.transit_network.lane_system.lanes;
    let (start, room) = (lanes[from].length - 9.0, lanes[out].length);
    let edge = core.region_graph.edge(lanes[out].edge_id);
    let inner = if edge.start_node == node { edge.end_node } else { edge.start_node };
    let [end, ahead] = [0.0, 10.0].map(|d| sample_lane_pose(&lanes[out], d).unwrap());
    let blocks = RoadBody {
        id: u32::MAX, pos: ahead.0, dir: Vector2::new(-ahead.1.z, ahead.1.x).normalized(),
        half_length: 5.0, half_width: 0.9, speed: 0.0, siren: false,
    };
    let (_, elsewhere) = turns_at(&core, Vector2::new(-240.0, 120.0));
    let mut stood = Vec::new();
    for kind in [0, VEHICLE_FREIGHT_VAN, VEHICLE_FREIGHT_DELIVERY] {
        for held in [false, true] {
            for (comes, dt) in (0..80).step_by(2).map(|k| (k, 0.1)).chain((0..16).map(|k| (k, 0.533))) {
                core.put_service(b, elsewhere[0][0], 5.0, elsewhere[0][1]);
                core.put_service(a, from, start, turn);
                core.agents.set_road_bodies(BodySource::Player, if held { std::slice::from_ref(&blocks) } else { &[] });
                let mut car = None;
                let (mut truck_gone, mut car_gone) = (false, false);
                for tick in 0..(60.0 / dt) as u32 {
                    if tick == comes {
                        let at = Vector2::new(end.0.x, end.0.z);
                        let lanes = &core.transit_network.lane_system;
                        let i = core.agents.spawn_debug_car(vec![node, inner], lanes, out, at);
                        core.agents.agents.current_lane_id[i] = usize::MAX;
                        core.agents.agents.vehicle_type[i] = kind;
                        car = Some(core.agents.agent_handle(i));
                    }
                    if tick == (20.0 / dt) as u32 {
                        core.agents.set_road_bodies(BodySource::Player, &[]);
                    }
                    core.step_frame(dt);
                    truck_gone |= core.service_place(a).is_none_or(|(lane, d)| lane == out && d > 15.0);
                    car_gone |= car.is_some_and(|car| core.agents.resolve_agent(car).is_none_or(|i| {
                        core.agents.agents.current_lane_id[i] == out && core.agents.agents.lane_distance[i] > 15.0
                    }));
                    if truck_gone && car_gone {
                        break;
                    }
                }
                if !(truck_gone && car_gone) {
                    stood.push((kind, held, comes, dt, core.service_place(a), truck_gone, car_gone));
                }
                if let Some(i) = car.and_then(|car| core.agents.resolve_agent(car)) {
                    core.agents.kill_agent(i, &mut core.allocator);
                }
            }
        }
    }
    assert!(stood.is_empty(), "of {room:.0} m, {} stand for good: {:?}", stood.len(), &stood[..stood.len().min(12)]);
}

// What the fleet and the bins do in a saved city: `METRUM_SERVICE_SAVE`, `METRUM_SERVICE_MODS`.
#[test]
#[ignore = "manual look at a save: METRUM_SERVICE_SAVE, METRUM_SERVICE_MODS; release build"]
fn the_fleet_in_a_saved_city() {
    let save = std::env::var("METRUM_SERVICE_SAVE").expect("save");
    let mods = std::env::var("METRUM_SERVICE_MODS").expect("mods");
    crate::debug::work::set_city_checks(false);
    let mut core = crate::nodes::sim::core::tests::strand_dump_fixtures::load(&save, &mods);
    core.prepare_site_queries();
    let mut slow = 0.0_f64;
    for i in 0..core.allocator.buildings.len() {
        let started = std::time::Instant::now();
        let bins: Vec<_> = core.garbage_of(i).2.iter().map(|bin| bin.kind).collect();
        let took = started.elapsed().as_secs_f64() * 1e3;
        slow = slow.max(took);
        let walls = core.allocator.building_sites[i].yard_walls().count();
        let b = &core.allocator.buildings[i];
        eprintln!("{took:.2} ms {} {:?} walls {walls} {bins:?}", b.asset_id, b.zone_type);
    }
    eprintln!("slowest plan {slow:.2} ms");
    for asset in [DEPOT, STATION] {
        let spots: Vec<Vector2> = (core.allocator.buildings.iter())
            .flat_map(|b| {
                (0..16).map(|k| {
                    let turn = Vector2::from_angle(k as f32 * std::f32::consts::TAU / 16.0);
                    Vector2::new(b.center_x, b.center_y) + turn * 60.0
                })
            })
            .collect();
        let placed = spots.into_iter().find_map(|p| place_explicit(&mut core, asset, p).ok());
        eprintln!("{asset}: {:?}", placed.map(|i| core.building_key(i)));
    }
    core.time.speed_multiplier = 1.0;
    // By vehicle: the frames it stood since it last moved, and its longest stand.
    let mut stood: HashMap<u32, (u32, u32)> = HashMap::new();
    let (mut overlaps, mut deepest) = (0_u32, 0.0_f32);
    for frame in 0..216_000 {
        core.step_frame(1.0 / 30.0);
        for v in core.seen_services() {
            let (now, longest) = stood.entry(v.id).or_default();
            *now = if v.speed > 0.05 { 0 } else { *now + 1 };
            if *now > *longest {
                *longest = *now;
                if *now % 3_000 == 0 {
                    eprintln!("{} stands for {} s at {} s", v.id, *now / 30, frame / 30);
                    for hold in core.service_holds() {
                        eprintln!("       {hold}");
                    }
                }
            }
        }
        let deep = core.service_overlap();
        overlaps += u32::from(deep > 0.3);
        if deep > deepest + 0.2 {
            deepest = deep;
            eprintln!("overlap of {deep:.1} m at {} s", frame / 30);
            for hold in core.service_holds() {
                eprintln!("       {hold}");
            }
        }
        if frame % 18_000 == 0 {
            let rows: Vec<String> = (core.seen_services())
                .map(|v| {
                    format!(
                        "{}{:?} ({:.0},{:.0}) {:.1} m/s{}{}",
                        v.id, v.duty, v.at.x, v.at.z, v.speed,
                        if v.on_lane { "" } else { " yard" },
                        if v.works { " bins" } else { "" },
                    )
                })
                .collect();
            eprintln!("{:>4} s loads {:?}: {}", frame / 30, core.truck_loads(), rows.join("; "));
        }
    }
    eprintln!("frames with an overlap {overlaps}, deepest {deepest:.1} m");
    for (id, (_, longest)) in stood {
        eprintln!("{id} stood for {} s at most", longest / 30);
    }
}
