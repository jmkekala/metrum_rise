// SPDX-License-Identifier: GPL-3.0-or-later

//! Counts drawn cars that stand in each other at junctions (`TRAFFIC-09`): over the mornings of a
//! populated city, 06:00 to 10:00 at 1x, the pairs of vehicles in and near junctions whose drawn
//! boxes, the length and width of their own models, overlap by more than [`DEPTH_M`], by hour and
//! by kind of pair, with the vehicles that entered a junction and how long each stood before it.
//! Ignored; `JUNCTION_VEHICLES` names a mods folder with a vehicle pack, `JUNCTION_RESIDENTS` and
//! `JUNCTION_DAYS` size the run, `JUNCTION_SAVE` follows one save for `JUNCTION_SECONDS` instead
//! and lists every episode.

use super::super::frame::FRAME_DT_S;
use super::PopulatedCity;
use super::stock::install_city_stock;
use crate::assets::{AssetRegistry, scan_pack_dir};
use crate::nodes::sim::core::state::SimCore;
use crate::nodes::sim::render::vehicle_catalogue::VehicleCatalogue;
use crate::simulation::core::config::WorldConfig;
use crate::simulation::economy::agents::tick::lane_body;
use crate::simulation::economy::agents::{MODE_CAR, TRANSIT_INTERSECTION, TRANSIT_NETWORK};
use crate::simulation::network::lanes::LaneType;
use godot::prelude::Vector2;
use std::collections::{BTreeMap, HashMap};

// The least overlap counted, metres along the axis on which the boxes part soonest.
const DEPTH_M: f32 = 0.2;
// How far from a junction's mouth a car on a road lane is near it.
const NEAR_M: f32 = 25.0;
// Boxes are tested on every sixth frame, ten times a second.
const SAMPLE_FRAMES: u64 = 6;
// A pair apart this many seconds starts a new episode when it meets again.
const APART_S: f64 = 2.0;
// A car under this speed stands.
const STANDS_MS: f32 = 0.5;
// The approach a wait is counted on.
const APPROACH_M: f32 = 80.0;
// How close to the mouth the front of a car at the line is.
const LINE_M: f32 = 0.2;

/// A turn a car makes or has just made: approach lane, connector, exit lane.
type Turn = (usize, usize, usize);

#[derive(Clone, Copy)]
struct Box2 {
    at: Vector2,
    nose: Vector2,
    half: [f32; 2],
}

impl Box2 {
    // How deep the boxes lie in each other: the least over the four side axes, negative apart.
    fn depth(&self, other: &Self) -> f32 {
        let reach = |b: &Self, axis: Vector2| {
            b.half[0] * b.nose.dot(axis).abs() + b.half[1] * b.nose.cross(axis).abs()
        };
        [self.nose, other.nose]
            .into_iter()
            .flat_map(|n| [n, Vector2::new(-n.y, n.x)])
            .map(|axis| reach(self, axis) + reach(other, axis) - (other.at - self.at).dot(axis).abs())
            .fold(f32::MAX, f32::min)
    }
}

struct Car {
    id: u64,
    row: usize,
    lane: usize,
    turn: Option<Turn>,
    pressed: bool,
    speed: f32,
    shape: Box2,
}

// What of the lanes the count reads: each vehicle lane's approach (of a connector) and whether a
// junction of three or more vehicle arms lies at its start and end.
struct Map {
    from: Vec<usize>,
    junction: Vec<[bool; 2]>,
}

impl Map {
    fn of(core: &SimCore) -> Self {
        let (graph, lanes) = (&core.region_graph, &core.transit_network.lane_system.lanes);
        let mut from = vec![usize::MAX; lanes.len()];
        for (id, lane) in lanes.iter().enumerate() {
            for &next in lane.next_lanes.iter() {
                if lane.edge_id != usize::MAX && lanes[next].edge_id == usize::MAX {
                    from[next] = id;
                }
            }
        }
        let arms = |node: u32| {
            graph.node_adjacency(node).iter().filter(|&&edge| {
                let edge = graph.edge(edge);
                !edge.deleted && edge.fwd_lanes + edge.bkw_lanes > 0
            }).count() >= 3
        };
        let junction = lanes.iter().map(|lane| {
            if lane.lane_type != LaneType::Vehicle {
                [false; 2]
            } else if lane.edge_id == usize::MAX {
                [arms(lane.node_id as u32); 2]
            } else {
                let edge = graph.edge(lane.edge_id);
                let ends = [arms(edge.start_node), arms(edge.end_node)];
                if lane.is_fwd { ends } else { [ends[1], ends[0]] }
            }
        }).collect();
        Self { from, junction }
    }
}

#[derive(Default)]
struct Hour {
    entered: u32,
    pressed: u32,
    waits: Vec<f32>,
    at_line: Vec<f32>,
    // By kind of pair: episodes, those with a car that pressed, those with a standing car, the
    // deepest overlap and the pair seconds.
    pairs: BTreeMap<&'static str, (u32, u32, u32, f32, f32)>,
}

struct Episode {
    last: f64,
    kind: &'static str,
    hour: u32,
    pressed: bool,
    stood: bool,
    deepest: f32,
    seconds: f32,
    begun: String,
}

struct Count {
    map: Map,
    // The last connector of each car and whether it pressed into it.
    turns: HashMap<u64, (Turn, bool)>,
    lanes: HashMap<u64, usize>,
    // The seconds each car has stood on its approach, and those of them at the line.
    waits: HashMap<u64, [f32; 2]>,
    open: HashMap<(u64, u64), Episode>,
    hours: BTreeMap<u32, Hour>,
    sizes: Vec<[f32; 2]>,
    list: bool,
    clock: f64,
}

impl Count {
    fn new(core: &SimCore, list: bool) -> Self {
        Self {
            map: Map::of(core), turns: HashMap::new(), lanes: HashMap::new(),
            waits: HashMap::new(), open: HashMap::new(), hours: BTreeMap::new(),
            sizes: core.vehicle_catalogue.looks.iter().map(|look| {
                let [length, width, _] = core.vehicle_catalogue.models[usize::from(look.model)].size;
                [length * 0.5, width * 0.5]
            }).collect(),
            list, clock: 0.0,
        }
    }

    fn frame(&mut self, core: &SimCore, sample: bool) {
        self.clock += FRAME_DT_S;
        let agents = &core.agents.agents;
        let lanes = &core.transit_network.lane_system.lanes;
        if self.map.from.len() != lanes.len() {
            self.map = Map::of(core);
        }
        let hour = u32::from(core.time.minute_of_day) / 60;
        let mut cars = Vec::new();
        for i in 0..agents.len() {
            let lane = agents.current_lane_id[i];
            if agents.transit_mode[i] != MODE_CAR
                || !matches!(agents.transit[i], TRANSIT_NETWORK | TRANSIT_INTERSECTION)
                || lane >= lanes.len()
            {
                continue;
            }
            let (id, d, speed) = (agents.render_id[i], agents.lane_distance[i], agents.speed[i]);
            let connector = lanes[lane].edge_id == usize::MAX;
            let left = lanes[lane].length - d;
            let [at_start, at_end] = self.map.junction[lane];
            if self.lanes.insert(id, lane) != Some(lane) && connector {
                let from = self.map.from[lane];
                let pressed = at_end && pressed(core, from, i);
                self.turns.insert(id, ((from, lane, lanes[lane].next_lanes[0]), pressed));
                if at_end {
                    let book = self.hours.entry(hour).or_default();
                    book.entered += 1;
                    book.pressed += u32::from(pressed);
                    let [wait, line] = self.waits.remove(&id).unwrap_or_default();
                    book.waits.push(wait);
                    book.at_line.push(line);
                    if self.list && wait > 60.0 {
                        println!(
                            "WAIT {wait:.0} s, {line:.1} s at the line of lane {from} into {lane}, \
                             minute {}{}",
                            core.time.minute_of_day, if pressed { " pressed" } else { "" },
                        );
                    }
                }
            }
            if !connector && at_end && left < APPROACH_M && speed < STANDS_MS {
                let body = lane_body(MODE_CAR, agents.vehicle_type[i]);
                let wait = self.waits.entry(id).or_default();
                wait[0] += FRAME_DT_S as f32;
                wait[1] += if left < body.front() + LINE_M { FRAME_DT_S as f32 } else { 0.0 };
            }
            if !sample
                || !(connector && at_end || at_end && left < NEAR_M || at_start && d < NEAR_M)
            {
                continue;
            }
            let turn = self.turns.get(&id).filter(|(t, _)| t.1 == lane || t.2 == lane && d < NEAR_M);
            let (Some((at, nose, true, _)), Some((key, _))) =
                (core.posed_car_pose(i), core.posed_car_custom(i))
            else {
                continue;
            };
            let half = self.sizes[usize::from(key) / 4];
            cars.push(Car {
                id, row: i, lane, turn: turn.map(|t| t.0), pressed: turn.is_some_and(|t| t.1),
                speed, shape: Box2 { at, nose, half },
            });
        }
        if sample {
            self.pairs(core, &cars, hour);
        }
    }

    fn pairs(&mut self, core: &SimCore, cars: &[Car], hour: u32) {
        let cell = |p: Vector2| ((p.x / 16.0).floor() as i32, (p.y / 16.0).floor() as i32);
        let mut cells: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        for (k, car) in cars.iter().enumerate() {
            cells.entry(cell(car.shape.at)).or_default().push(k);
        }
        for (k, a) in cars.iter().enumerate() {
            let (x, z) = cell(a.shape.at);
            for (x, z) in (-1..=1).flat_map(|dx| (-1..=1).map(move |dz| (x + dx, z + dz))) {
                for &j in cells.get(&(x, z)).into_iter().flatten().filter(|&&j| j < k) {
                    let b = &cars[j];
                    let depth = a.shape.depth(&b.shape);
                    if depth > DEPTH_M {
                        self.meet(core, a, b, depth, hour);
                    }
                }
            }
        }
        let clock = self.clock;
        let ended: Vec<_> = (self.open.iter())
            .filter(|(_, e)| clock - e.last > APART_S).map(|(&pair, _)| pair).collect();
        for pair in ended {
            self.close(pair);
        }
    }

    fn meet(&mut self, core: &SimCore, a: &Car, b: &Car, depth: f32, hour: u32) {
        let clock = self.clock;
        let e = self.open.entry((a.id.min(b.id), a.id.max(b.id))).or_insert_with(|| {
            let agents = &core.agents.agents;
            let side = |c: &Car| format!(
                "car {} at {:.1},{:.1} size {:.2}x{:.2} lane {} d {:.1} turn {:?} speed {:.1}{}",
                c.id, c.shape.at.x, c.shape.at.y, 2.0 * c.shape.half[0], 2.0 * c.shape.half[1],
                c.lane, agents.lane_distance[c.row], c.turn, c.speed,
                if c.pressed { " pressed" } else { "" },
            );
            Episode {
                last: clock, kind: kind(core, a, b), hour, pressed: false, stood: false,
                deepest: 0.0, seconds: 0.0,
                begun: format!("t {clock:.1} minute {} | {} | {}", core.time.minute_of_day, side(a), side(b)),
            }
        });
        e.last = clock;
        e.deepest = e.deepest.max(depth);
        e.seconds += (SAMPLE_FRAMES as f64 * FRAME_DT_S) as f32;
        e.pressed |= a.pressed || b.pressed;
        e.stood |= a.speed < STANDS_MS || b.speed < STANDS_MS;
    }

    fn close(&mut self, pair: (u64, u64)) {
        let e = self.open.remove(&pair).expect("an open episode");
        if self.list {
            println!("EPISODE {} {:.2} m {:.1} s {}", e.kind, e.deepest, e.seconds, e.begun);
        }
        let row = self.hours.entry(e.hour).or_default().pairs.entry(e.kind).or_default();
        row.0 += 1;
        row.1 += u32::from(e.pressed);
        row.2 += u32::from(e.stood);
        row.3 = row.3.max(e.deepest);
        row.4 += e.seconds;
    }

    // Ends the open episodes and waits, a car still waiting counted in the last hour.
    fn finish(&mut self) {
        let open: Vec<_> = self.open.keys().copied().collect();
        open.into_iter().for_each(|pair| self.close(pair));
        let still: Vec<f32> = self.waits.drain().map(|(_, [wait, _])| wait).collect();
        if let Some(mut last) = self.hours.last_entry() {
            last.get_mut().waits.extend(still);
        }
        self.turns.clear();
        self.lanes.clear();
    }

    fn print(&mut self, label: &str) {
        for (hour, book) in &mut self.hours {
            book.waits.sort_by(f32::total_cmp);
            book.at_line.sort_by(f32::total_cmp);
            let of = |waits: &[f32], share: f32| {
                let n = waits.len();
                if n == 0 { 0.0 } else { waits[((n - 1) as f32 * share) as usize] }
            };
            let at = |share: f32| of(&book.waits, share);
            println!(
                "HOUR {label} {hour:02} entered {} pressed {} waits {} median {:.1} p95 {:.1} \
                 longest {:.1} over60 {} at the line p95 {:.1} longest {:.1}",
                book.entered, book.pressed, book.waits.len(), at(0.5), at(0.95), at(1.0),
                book.waits.iter().filter(|&&w| w > 60.0).count(),
                of(&book.at_line, 0.95), of(&book.at_line, 1.0),
            );
            for (kind, (n, pressed, stood, deepest, seconds)) in &book.pairs {
                println!(
                    "PAIR {label} {hour:02} {kind}: {n} pressed {pressed} stood {stood} \
                     deepest {deepest:.2} seconds {seconds:.0}"
                );
            }
        }
    }
}

// What the pair does at its junction. `queue`: one lane or one turn, one behind the other;
// `parting`: two turns from one lane; `merge`: two turns into one lane; `crossing`: two other
// turns; `own approach`: a turning car and one behind it on its approach lane; `next lane`: a
// turning car and one on a neighbour lane of its approach; `other arm`: a turning car and one
// before the junction on another arm; `side by side`: both before or past it on two lanes.
fn kind(core: &SimCore, a: &Car, b: &Car) -> &'static str {
    let edge = |lane: usize| {
        let lane = &core.transit_network.lane_system.lanes[lane];
        (lane.edge_id, lane.is_fwd)
    };
    match (a.turn, b.turn) {
        _ if a.lane == b.lane => "queue",
        (Some(s), Some(t)) if s.1 == t.1 => "queue",
        (Some(s), Some(t)) if s.0 == t.0 => "parting",
        (Some(s), Some(t)) if s.2 == t.2 => "merge",
        (Some(_), Some(_)) => "crossing",
        (Some(t), None) | (None, Some(t)) => {
            let waits = if a.turn.is_none() { a.lane } else { b.lane };
            if waits == t.0 {
                "own approach"
            } else if edge(waits) == edge(t.0) {
                "next lane"
            } else {
                "other arm"
            }
        }
        (None, None) => "side by side",
    }
}

// Whether car `i` went from `from` without regard to crossing vehicles in the last tick.
fn pressed(core: &SimCore, from: usize, i: usize) -> bool {
    core.agents.junctions.presses(from, i, &core.transit_network.lane_system)
}

fn env<T: std::str::FromStr>(name: &str, default: T) -> T {
    std::env::var(name).ok().and_then(|value| value.parse().ok()).unwrap_or(default)
}

// The models of the vehicle packs in the folder `JUNCTION_VEHICLES`, for their sizes.
fn load_vehicles(core: &mut SimCore) {
    let folder = std::env::var("JUNCTION_VEHICLES").expect("JUNCTION_VEHICLES names a mods folder");
    let mut registry = AssetRegistry::new();
    for pack in scan_pack_dir(std::path::Path::new(&folder)).packs {
        for (manifest, dir) in pack.assets {
            if manifest.vehicle.is_some() {
                registry.register(&pack.pack.pack_id, manifest, dir);
            }
        }
    }
    core.vehicle_catalogue = VehicleCatalogue::from_registry(&registry);
    assert!(!core.vehicle_catalogue.looks.is_empty(), "no vehicle in {folder}");
}

#[test]
#[ignore = "probe: JUNCTION_VEHICLES names a mods folder with a vehicle pack"]
fn cars_drawn_in_each_other_at_junctions() {
    if let Ok(save) = std::env::var("JUNCTION_SAVE") {
        let mut core = SimCore {
            benchmark_mode: true,
            ..SimCore::new(WorldConfig::new(2048.0, 2048.0, 40.0, 10.0))
        };
        install_city_stock(&mut core);
        core.load_game_internal(&save).unwrap();
        load_vehicles(&mut core);
        core.time.speed_multiplier = 1.0;
        let mut count = Count::new(&core, true);
        for frame in 0..60 * env("JUNCTION_SECONDS", 24_u64) {
            core.step_frame(FRAME_DT_S);
            count.frame(&core, frame % SAMPLE_FRAMES == 0);
        }
        count.finish();
        count.print("save");
        return;
    }
    let mut core = PopulatedCity::build(env("JUNCTION_RESIDENTS", 10_000)).core;
    load_vehicles(&mut core);
    let fast = core.time.speed_multiplier;
    let first = core.time.day_index + 1;
    let mut count = Count::new(&core, std::env::var_os("JUNCTION_LIST").is_some());
    for day in first..first + env("JUNCTION_DAYS", 3_u32) {
        core.time.speed_multiplier = fast;
        while (core.time.day_index, core.time.minute_of_day) < (day, 6 * 60) {
            core.step_frame(FRAME_DT_S);
        }
        core.time.speed_multiplier = 1.0;
        let mut frame = 0;
        while core.time.minute_of_day < 10 * 60 {
            core.step_frame(FRAME_DT_S);
            count.frame(&core, frame % SAMPLE_FRAMES == 0);
            frame += 1;
        }
        count.finish();
        println!("DAY {day} agents {} frames {frame}", core.agents.agents.len());
    }
    count.print("all");
}
