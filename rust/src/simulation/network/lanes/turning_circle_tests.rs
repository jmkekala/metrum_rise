// SPDX-License-Identifier: GPL-3.0-or-later

//! Turning circles (`ROAD-149`) as vehicles drive them: the lanes of the road's one arm end at the
//! circle's mouth, every arriving lane leads to every leaving lane by a loop round the disc, no
//! tighter than the circle's path and on the disc's surface, and the game's bodies stay between the
//! kerbs on the way round.

use super::super::graph::{RegionGraph, RoadParking, SidewalkSides};
use super::super::roadbed::fixtures::{STREET, Stem, cul_de_sac, finalize, grass, road_edge};
use super::super::roadbed::{EdgeEnd, NodeArms, RoadProfile, RoadVec2, RoadbedSystem};
use super::super::turning_circles::{
    DIAMETER_RANGE_M, diameter_range_m, fillet_radius_m, path_radius_m,
};
use super::super::types::NodeType;
use super::trajectory_fixtures::measure_connectors;
use super::vehicle_junctions::{
    CirclePath, TurnKind, VehicleTurn, connector_turn, vehicle_lane_end, vehicle_mouth_frame,
};
use super::*;
use crate::simulation::economy::agents::tick::connector_turn_speed;
use crate::config::{
    CAR_BODY_LENGTH_M, CAR_JUNCTION_LATERAL_ACCEL_MS2, CAR_JUNCTION_SPEED_MS, TRUCK_BODY_LENGTH_M,
    VAN_BODY_LENGTH_M,
};

const STEM_M: f32 = 120.0;
// `f32` lane points and piece vertices against each other.
const ON_SURFACE_M: f32 = 2.0e-3;

fn stems() -> Vec<Stem> {
    vec![
        STREET,
        Stem { name: "2+2", lanes: [2, 2], ..STREET },
        Stem { name: "2+2 median", lanes: [2, 2], median: grass(5.0), ..STREET },
        Stem { name: "2+1", lanes: [2, 1], ..STREET },
        Stem { name: "right walk", sidewalks: SidewalkSides::RIGHT, ..STREET },
        Stem {
            name: "parking right",
            parking: RoadParking { left: false, right: true },
            ..STREET
        },
        Stem { name: "gravel", gravel: true, ..STREET },
    ]
}

// Roads with a lane across their axis.
fn across() -> Vec<Stem> {
    let parking = RoadParking { left: false, right: true };
    vec![
        Stem { name: "1+3", lanes: [1, 3], ..STREET },
        Stem { name: "3+1", lanes: [3, 1], ..STREET },
        Stem { name: "1+4", lanes: [1, 4], ..STREET },
        Stem { name: "2+1 parking right", lanes: [2, 1], parking, ..STREET },
    ]
}

// A lane across the road's axis shifts farther than the lead-in is long for: no straight before
// it, and its two arcs take the whole lead-in, tighter than the path. By road and diameter, the
// smallest radius and the path's (`ROAD-149`, open); every other road here has the room, and so has
// each from 30 m on, whose wide mouth lies farther out than the lead-in.
#[test]
fn only_a_lane_across_the_axis_shifts_tighter_than_the_path() {
    let mut tight = Vec::new();
    for stem in stems().into_iter().chain(across()) {
        for diameter_m in [floor_m(stem), 30.0, DIAMETER_RANGE_M[1]] {
            let graph = cul_de_sac(stem, Some(diameter_m), (0.0, 0.0, STEM_M), true);
            let path_m = path_radius_m(f64::from(0.5 * diameter_m));
            let loops = loops(&graph);
            let least_m = loops.iter().map(|(_, turn)| turn.min_radius_m()).fold(path_m, f64::min);
            if least_m < path_m - 1.0e-5 {
                tight.push(format!("{} {diameter_m} m: {least_m:.2} of {path_m}", stem.name));
            }
        }
    }
    let known = [
        "1+3 20 m: 6.39 of 7",
        "3+1 20 m: 6.39 of 7",
        "1+4 23.5 m: 7.75 of 8.75",
        "2+1 parking right 19 m: 6.03 of 6.5",
    ];
    assert_eq!(tight, known);
}

// A loop is driven no faster than its path allows, by the rule of every connector; a plain end's
// U-turn as if there were no circle anywhere. The circle's path follows a local rebuild.
#[test]
fn a_loop_is_driven_at_the_speed_of_its_path() {
    let speeds = |lanes: &LaneSystem, of: &LaneSystem, node: usize| {
        let connectors = lanes.node_lanes[&node].iter().map(|&id| &lanes.lanes[id]);
        connectors
            .filter(|lane| lane.lane_type == LaneType::Vehicle)
            .map(|lane| connector_turn_speed(lane, of))
            .collect::<Vec<_>>()
    };
    let none = LaneSystem::new();
    for stem in stems() {
        for diameter_m in [floor_m(stem), 30.0, DIAMETER_RANGE_M[1]] {
            let name = format!("{} {diameter_m} m", stem.name);
            let mut graph = cul_de_sac(stem, Some(diameter_m), (63.0, 0.05, STEM_M), true);
            let mut lanes = lanes_of(&mut graph);
            let path_m = 0.5 * diameter_m - 3.0;
            assert_eq!((lanes.circle_path_m(0), lanes.circle_path_m(1)), (Some(path_m), None));
            let wanted = (CAR_JUNCTION_LATERAL_ACCEL_MS2 * path_m).sqrt();
            assert!(wanted < CAR_JUNCTION_SPEED_MS);
            let on_loops = speeds(&lanes, &lanes, 0);
            assert!(on_loops.iter().all(|&speed| speed == wanted), "{name}: {on_loops:?}");
            assert_eq!(speeds(&lanes, &lanes, 1), speeds(&lanes, &none, 1), "{name}");

            let edges = std::collections::HashSet::from([0]);
            lanes.rebuild_edges_incremental(&mut graph, &edges);
            assert_eq!(speeds(&lanes, &lanes, 0), on_loops, "{name}: rebuilt");
            graph.set_turning_circle(0, None);
            finalize(&mut graph);
            lanes.rebuild_edges_incremental(&mut graph, &edges);
            assert_eq!(lanes.circle_path_m(0), None, "{name}: taken away");
            assert_eq!(speeds(&lanes, &lanes, 0), speeds(&lanes, &none, 0), "{name}");
        }
    }
}

fn floor_m(stem: Stem) -> f32 {
    diameter_range_m(cul_de_sac(stem, None, (0.0, 0.0, STEM_M), true).edge(0))[0]
}

fn lanes_of(graph: &mut RegionGraph) -> LaneSystem {
    let mut lanes = LaneSystem::new();
    lanes.rebuild(graph);
    lanes
}

// The end of the fixture's road at its circle, node 0.
fn circle_end(graph: &RegionGraph) -> EdgeEnd {
    if graph.edge(0).start_node == 0 { EdgeEnd::Start } else { EdgeEnd::End }
}

// The clips of the fixture's road at its circle and at its plain other end.
fn clips(graph: &RegionGraph) -> (f32, f32) {
    let edge = graph.edge(0);
    match circle_end(graph) {
        EdgeEnd::Start => (edge.start_clip, edge.end_clip),
        EdgeEnd::End => (edge.end_clip, edge.start_clip),
    }
}

// Each loop's exact curve, by its arriving and its leaving lane's index on the road.
fn loops(graph: &RegionGraph) -> Vec<((i8, i8), VehicleTurn)> {
    let circle = CirclePath::at(graph, 0).expect("a circle");
    let (edge, end) = (graph.edge(0), circle_end(graph));
    let frame = vehicle_mouth_frame(graph, 0, end).unwrap();
    let forward = 0..edge.fwd_lanes as i8;
    let backward = -(edge.bkw_lanes as i8)..0;
    let (from, to) = match end {
        EdgeEnd::Start => (backward, forward),
        EdgeEnd::End => (forward, backward),
    };
    let lane_end = |lane: i8| vehicle_lane_end(&frame, end, edge, lane);
    from.flat_map(|a| to.clone().map(move |b| (a, b)))
        .map(|(a, b)| {
            let turn = connector_turn(Some(&circle), &lane_end(a), &lane_end(b), &[]);
            ((a, b), turn.expect("a loop"))
        })
        .collect()
}

#[test]
fn every_lane_loops_round_the_circle_on_its_surface() {
    let mut longest = (0, 0.0_f32);
    for stem in stems() {
        for diameter_m in [floor_m(stem), 30.0, DIAMETER_RANGE_M[1]] {
            for (angle, grade, from_circle) in
                [(0.0, 0.0, true), (63.0, 0.05, true), (180.0, 0.05, false), (217.0, -0.05, false)]
            {
                let name = format!("{} {diameter_m} m at {angle} deg, {grade}", stem.name);
                let mut graph =
                    cul_de_sac(stem, Some(diameter_m), (angle, grade, STEM_M), from_circle);
                let mut roadbed = RoadbedSystem::new(64.0);
                roadbed.compile_dirty(&graph);
                let lanes = lanes_of(&mut graph);

                // The road's lanes end at the layout's mouth, and at the plain end run on.
                let mouth_m = {
                    let layout = NodeArms::collect(&graph, 0).unwrap().layout().unwrap();
                    layout.arms[0].mouth_station_m as f32
                };
                assert_eq!(clips(&graph), (mouth_m, 0.0), "{name}");
                for lane in lanes.lanes.iter().filter(|lane| lane.edge_id == 0) {
                    if lane.lane_type == LaneType::Vehicle {
                        let run_m = lane.geometry[0].distance_to(*lane.geometry.last().unwrap());
                        let wanted = (STEM_M - mouth_m) * (1.0 + grade * grade).sqrt();
                        assert!((run_m - wanted).abs() < 0.01, "{name}: a lane of {run_m} m");
                    }
                }

                let counts = measure_connectors(&graph, &roadbed, &lanes, [0], true);
                let edge = graph.edge(0);
                let pairs = usize::from(edge.fwd_lanes) * usize::from(edge.bkw_lanes);
                assert_eq!((counts.connectors, counts.u_turns), (pairs, pairs), "{name}");
                let faults = counts.failed + counts.end_line_misses + counts.end_angle_misses;
                assert_eq!(faults, 0, "{}", counts.report(&name));

                let node = graph.node(0).pos;
                let path_m = 0.5 * diameter_m - 3.0;
                let far = graph.node(1).pos;
                let beyond = Vector2::new(node.x - far.x, node.z - far.z).normalized();
                for &id in &lanes.node_lanes[&0] {
                    let lane = &lanes.lanes[id];
                    if lane.lane_type != LaneType::Vehicle {
                        continue;
                    }
                    if lane.length > longest.1 {
                        longest = (lane.geometry.len(), lane.length);
                    }
                    let mut behind_m = 0.0_f32;
                    for p in &lane.geometry {
                        let height = roadbed.carriageway_height_at(p.x, p.z);
                        let off = height.map_or(f32::INFINITY, |height| (p.y - height).abs());
                        assert!(off < ON_SURFACE_M, "{name}: {p} lies {off} m off the disc");
                        let from_node = Vector2::new(p.x - node.x, p.z - node.z);
                        behind_m = behind_m.max(from_node.dot(beyond));
                    }
                    assert!((behind_m - path_m).abs() < 0.03, "{name}: round {behind_m} m out");
                    // On the driving side: the way in lies beyond the axis on the driver's right.
                    let first = lane.geometry[0];
                    let side = Vector2::new(first.x - node.x, first.z - node.z);
                    let right = Vector2::new(-beyond.y, beyond.x);
                    let right = if crate::config::DRIVE_ON_LEFT { -right } else { right };
                    assert!(side.dot(right) > -1.0e-3, "{name}: the way in on the wrong side");
                }
                for (pair, turn) in loops(&graph) {
                    assert_eq!(turn.kind, TurnKind::Loop);
                    let radius_m = turn.min_radius_m();
                    assert!(radius_m >= f64::from(path_m) - 1.0e-5, "{name} {pair:?}: {radius_m}");
                }
            }
        }
    }
    eprintln!("ROAD-149: the longest loop has {} points over {:.1} m", longest.0, longest.1);
}

// A node whose circle is not drawn has no loop: a road too short for it, whose layout fails, runs
// its lanes on to the node and turns them there as a plain end does; and beside a second arm the
// node is a bend.
#[test]
fn a_circle_that_is_not_drawn_is_not_driven() {
    let short = |diameter_m| {
        let mut graph = cul_de_sac(STREET, diameter_m, (0.0, 0.0, 20.0), true);
        let lanes = lanes_of(&mut graph);
        assert!(CirclePath::at(&graph, 0).is_none());
        assert_eq!(clips(&graph), (0.0, 0.0));
        let ids = &lanes.node_lanes[&0];
        let connectors = ids.iter().map(|&id| &lanes.lanes[id]);
        connectors
            .filter(|lane| lane.lane_type == LaneType::Vehicle)
            .map(|lane| lane.geometry.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(short(Some(30.0)), short(None));

    let mut bend = cul_de_sac(STREET, Some(18.0), (0.0, 0.0, STEM_M), true);
    assert!(CirclePath::at(&bend, 0).is_some());
    let at = bend.node(0).pos;
    let side = at + Vector3::new(0.0, 0.0, 80.0);
    let far = bend.add_node(side, NodeType::Junction);
    bend.add_edge(road_edge(0, far, vec![at, side], 7.0));
    finalize(&mut bend);
    assert!(CirclePath::at(&bend, 0).is_none());
}

// A body on its way: how far it reaches ahead of and behind its lane point and its width, with
// a trailer or alone.
#[derive(Clone, Copy)]
struct Body {
    name: &'static str,
    ahead_m: f64,
    behind_m: f64,
    width_m: f64,
    towed: bool,
}

const fn single(name: &'static str, length_m: f32, width_m: f64) -> Body {
    let half_m = 0.5 * length_m as f64;
    Body { name, ahead_m: half_m, behind_m: half_m, width_m, towed: false }
}

// Lengths of the lanes' classes, widths of their models' boxes (`assets/asset/vehicle.rs`).
const CAR: Body = single("car", CAR_BODY_LENGTH_M, 1.80);
const VAN: Body = single("van", VAN_BODY_LENGTH_M, 2.10);
const TRUCK: Body = single("truck", TRUCK_BODY_LENGTH_M, 2.55);
// The bundled timber train (`RENDER-101`): the truck's tow behind its lane point, the dolly's
// length to its axle and turntable, the trailer's to its axles, and its body about the turntable.
const TRAIN: Body = Body {
    name: "truck and trailer",
    ahead_m: 5.0,
    behind_m: TOW_M,
    width_m: 2.55,
    towed: true,
};
const TOW_M: f64 = 4.60;
const DOLLY_M: f64 = 3.60;
const TRAILER_M: f64 = 8.70;
const TRAILER_BODY_M: [f64; 2] = [1.60, 11.30];

// The least distance of `body` from the kerb line, inside positive, over the last 40 m of the
// stem, the loop and the first 40 m back, with where the least lies; the truck's own box and the
// trailer's apart. A follower's point trails its hitch as the drawn train's does.
fn sweep(graph: &RegionGraph, turn: &VehicleTurn, body: Body) -> [(f64, RoadVec2); 2] {
    const STEP_M: f64 = 0.05;
    const STEM_RUN_M: f64 = 40.0;
    let mut arms = NodeArms::collect(graph, 0).unwrap();
    let layout = arms.layout().unwrap();
    let rim = layout.sectors[0].circle.unwrap();
    // Out along the road, which starts at its circle, and to its left: the layout's stations and
    // offsets.
    let (edge, at, far) = (graph.edge(0), graph.node(0).pos, graph.node(1).pos);
    assert_eq!(edge.start_node, 0);
    let profile = RoadProfile::for_edge(edge);
    let half_m = [true, false].map(|side| f64::from(profile.side_half_widths_m(side).0));
    let out = RoadVec2::new(f64::from(far.x - at.x), f64::from(far.z - at.z)).normalize();
    let road = |p: RoadVec2| ((p - layout.node).dot(out), out.perp_dot(p - layout.node));
    let inside_m = |p: RoadVec2| {
        let (station_m, offset_m) = road(p);
        let side = usize::from(offset_m < 0.0);
        let fillet = rim.fillets[side];
        let on_disc_m = rim.radius_m - p.distance(layout.node);
        let on_stem_m = if station_m >= rim.stations_m[side] {
            half_m[side] - offset_m.abs()
        } else {
            // Beside the fillet, between its centre and where it touches the disc.
            let touch = layout.node + (fillet - layout.node).normalize() * rim.radius_m;
            let (touch_m, _) = road(touch);
            if station_m < touch_m || offset_m.abs() > road(fillet).1.abs() {
                f64::NEG_INFINITY
            } else {
                p.distance(fillet) - fillet_radius_m(rim.radius_m)
            }
        };
        on_disc_m.max(on_stem_m)
    };
    let mut worst = [(f64::INFINITY, RoadVec2::ZERO); 2];
    let mut measure = |part: usize, point: RoadVec2, nose: RoadVec2, reach_m: [f64; 2]| {
        for k in 0..=40 {
            let along_m = reach_m[0] - (reach_m[0] + reach_m[1]) * f64::from(k) / 40.0;
            for side in [-0.5, 0.5] {
                let p = point + nose * along_m + nose.perp() * (side * body.width_m);
                let margin_m = inside_m(p);
                if margin_m < worst[part].0 {
                    worst[part] = (margin_m, road(p).into());
                }
            }
        }
    };
    let (start, incoming) = turn.pose(0.0);
    let (end, outgoing) = turn.pose(turn.length_m());
    let steps = ((turn.length_m() + 2.0 * STEM_RUN_M) / STEP_M) as usize;
    let mut points = [start - incoming * (STEM_RUN_M + TOW_M + DOLLY_M); 2];
    points[1] = points[0] - incoming * TRAILER_M;
    for step in 0..=steps {
        let distance_m = step as f64 * STEP_M - STEM_RUN_M;
        let (point, nose) = if distance_m < 0.0 {
            (start + incoming * distance_m, incoming)
        } else if distance_m > turn.length_m() {
            (end + outgoing * (distance_m - turn.length_m()), outgoing)
        } else {
            turn.pose(distance_m)
        };
        measure(0, point, nose, [body.ahead_m, body.behind_m]);
        if body.towed {
            let follow = |hitch: RoadVec2, at: RoadVec2, length_m: f64| {
                hitch - (hitch - at).normalize() * length_m
            };
            points[0] = follow(point - nose * TOW_M, points[0], DOLLY_M);
            points[1] = follow(points[0], points[1], TRAILER_M);
            let nose = (points[0] - points[1]).normalize();
            measure(1, points[0], nose, TRAILER_BODY_M);
        }
    }
    worst
}

#[test]
fn cars_vans_and_trucks_stay_between_the_kerbs() {
    for stem in stems().into_iter().chain(across()) {
        for diameter_m in [floor_m(stem), 30.0, DIAMETER_RANGE_M[1]] {
            let graph = cul_de_sac(stem, Some(diameter_m), (0.0, 0.0, STEM_M), true);
            for (pair, turn) in loops(&graph) {
                for body in [CAR, VAN, TRUCK] {
                    let [(margin_m, at), _] = sweep(&graph, &turn, body);
                    let name = format!("{} on {} {diameter_m} m {pair:?}", body.name, stem.name);
                    assert!(margin_m >= 0.0, "{name}: {margin_m:.3} m at {at}");
                }
            }
        }
    }
}

// The wide mouth of 30 m and more (round CW): the trailer of a truck and trailer too, on the drawn
// path through the built rim, from every lane to every lane.
#[test]
fn a_truck_and_trailer_stays_between_the_kerbs_from_30_m_on() {
    for stem in &stems()[..3] {
        for diameter_m in [30.0, 33.0, 36.0] {
            let graph = cul_de_sac(*stem, Some(diameter_m), (0.0, 0.0, STEM_M), true);
            let mut least = (f64::INFINITY, f64::INFINITY);
            for (pair, turn) in loops(&graph) {
                let [(own_m, _), (trailer_m, at)] = sweep(&graph, &turn, TRAIN);
                let name = format!("{} {diameter_m} m {pair:?}", stem.name);
                assert!(own_m >= 0.0 && trailer_m >= 0.0, "{name}: {own_m} {trailer_m} m at {at}");
                least = (least.0.min(own_m), least.1.min(trailer_m));
            }
            eprintln!("ROAD-149: {} {diameter_m} m: {:.3} {:.3} m", stem.name, least.0, least.1);
        }
    }
}

#[test]
#[ignore = "record of the bodies' margins to the kerb round a turning circle (ROAD-149, round CD2)"]
fn kerb_margins_of_every_body_round_the_circle() {
    for stem in stems().into_iter().chain(across()) {
        for diameter_m in [floor_m(stem), 30.0, DIAMETER_RANGE_M[1]] {
            let mut graph = cul_de_sac(stem, Some(diameter_m), (0.0, 0.0, STEM_M), true);
            let (mouth_m, _) = clips(&graph);
            let lanes = lanes_of(&mut graph);
            let connectors = lanes.node_lanes[&0].iter().map(|&id| &lanes.lanes[id]);
            for lane in connectors.filter(|lane| lane.lane_type == LaneType::Vehicle) {
                let speed = connector_turn_speed(lane, &lanes);
                let (points, length_m) = (lane.geometry.len(), lane.length);
                println!(
                    "{} {diameter_m} m: mouth {mouth_m:.2}, loop {length_m:.1} m, {points} points, \
                     {speed:.2} m/s",
                    stem.name
                );
            }
            for (pair, turn) in loops(&graph) {
                for body in [CAR, VAN, TRUCK, TRAIN] {
                    let [own, trailer] = sweep(&graph, &turn, body);
                    println!("  {pair:?} {}: {:.3} m at {:.1}", body.name, own.0, own.1);
                    if body.towed {
                        println!("  {pair:?} its trailer: {:.3} m at {:.1}", trailer.0, trailer.1);
                    }
                }
            }
        }
    }
}
