// SPDX-License-Identifier: GPL-3.0-or-later

//! The block store's benchmark fixture (`PARCEL-06` round B5, `docs/parcels.md` section 3.12),
//! public so the Criterion bench (`benches/parcel_blocks_benchmark.rs`) can drive it, as the
//! road tool's fixture is (`nodes::sim::road_tool::bench`). The store's tests use the same
//! edits (`blocks/tests/store.rs`), so the benchmark times what the tests compare with blocks
//! from nothing.
//!
//! What is here is what a benchmark cannot reach from outside the crate:
//!
//! - [`CityRoads`]: the road graph of the populated benchmark city
//!   (`PopulatedCity::build`) and its world, and a file of them. The city takes about a minute
//!   and several gigabytes to build, and only its roads are read; a run that is timed, or
//!   recorded by a heap or CPU profiler, reads the file instead.
//! - [`city_variant`] and [`wide_world`]: the backgrounds of the locality check, the city with
//!   its far half removed, as it is, and doubled.
//! - [`CityStreet`]: the two edits, a street through a block inside the city and a street out
//!   of its west edge into open land, and the roads they are tried at.
//! - [`lay_out`] and [`commit_roads`]: a road edit as a commit makes it, the graph laid out and
//!   the roadbed compiling and installing the pieces of the changed records.
//!
//! Nothing in the running game calls this module.

use super::WorldFrame;
use crate::nodes::sim::core::PopulatedCity;
use crate::simulation::network::graph::SidewalkWidths;
use crate::simulation::network::graph::{
    Edge, MedianStyle, RegionGraph, RoadMedian, RoadParking, RoadPocket, RoundaboutRing,
    SidewalkSides,
};
use crate::simulation::network::roadbed::{RoadbedRestore, RoadbedSystem};
use crate::simulation::network::topology::split_edge_graph;
use crate::simulation::network::types::{EdgeClass, NodeType, TransitType, VehicleFrontageAccess};
use godot::prelude::Vector3;
use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::Path;

// The first line of a file of city roads.
const HEADER: &str = "metrum-rise city roads 1";

// The values of the enums a road record holds, in the order of their numbers in the file.
const NODE_TYPES: [NodeType; 7] = [
    NodeType::Junction,
    NodeType::Station,
    NodeType::Harbor,
    NodeType::Airport,
    NodeType::Transfer,
    NodeType::Border,
    NodeType::LaneTransition,
];
const TRANSIT_TYPES: [TransitType; 5] = [
    TransitType::Road,
    TransitType::Rail,
    TransitType::Ship,
    TransitType::Air,
    TransitType::Foot,
];
const EDGE_CLASSES: [EdgeClass; 3] = [EdgeClass::Standard, EdgeClass::Bridge, EdgeClass::Tunnel];
const FRONTAGE: [VehicleFrontageAccess; 2] = [
    VehicleFrontageAccess::SameSideOnly,
    VehicleFrontageAccess::BothSides,
];

// The number of `value` in `all`.
fn number_of<T: PartialEq + std::fmt::Debug>(all: &[T], value: T) -> usize {
    all.iter()
        .position(|v| *v == value)
        .unwrap_or_else(|| panic!("{value:?} has no number in the file of city roads"))
}

/// The road graph of a benchmark city and the frame of its world.
pub struct CityRoads {
    /// The city's road graph, as its builder left it.
    pub graph: RegionGraph,
    /// The frame of the city's world.
    pub world: WorldFrame,
}

impl CityRoads {
    /// Builds the populated benchmark city of `residents` residents and keeps its road graph
    /// and world: about a minute and several gigabytes for 30,000, so a caller that builds it
    /// holds the run lock and keeps the build out of any timed part.
    pub fn build(residents: u32) -> CityRoads {
        let (core, _) = PopulatedCity::build(residents).into_core();
        CityRoads {
            world: WorldFrame::of_world(&core.config),
            graph: core.region_graph,
        }
    }

    /// Writes the roads to the file `path`: every node and edge record with the node's turn
    /// rules and crossing overrides, each number whole and each coordinate by its bits, so
    /// that [`Self::read`] gives the same records.
    ///
    /// Panics on a graph that holds what the file has no place for: a merged or retired node, a
    /// turning circle, or a turn rule without a target. The benchmark city has none. `O(graph)`.
    pub fn write(&self, path: &Path) -> std::io::Result<()> {
        let graph = &self.graph;
        let mut out = String::new();
        let bits = |out: &mut String, p: Vector3| {
            for v in [p.x, p.y, p.z] {
                let _ = write!(out, " {:x}", v.to_bits());
            }
        };
        let (o, f) = (self.world.origin, self.world.far);
        let _ = writeln!(out, "{HEADER}\nworld {} {} {} {}", o[0], o[1], f[0], f[1]);
        let _ = writeln!(out, "nodes {}", graph.node_count());
        for id in 0..graph.node_count() as u32 {
            let node = graph.node(id);
            assert!(
                graph.get_valid_node(id) == id && !node.retired && node.turning_circle.is_none(),
                "node {id} is merged, retired or a turning circle: the file of city roads has no \
                 place for it"
            );
            let _ = write!(out, "n {}", number_of(&NODE_TYPES, node.node_type));
            bits(&mut out, node.pos);
            // the crossing overrides and the turn rules, in the order of their keys; a rule's
            // targets in their own order
            let mut crossings: Vec<(usize, bool)> = (node
                .crosswalk_overrides
                .iter()
                .map(|(&edge, &on)| (edge, on)))
            .collect();
            crossings.sort_unstable();
            let _ = write!(out, " {}", crossings.len());
            for (edge, on) in crossings {
                let _ = write!(out, " {edge} {}", u8::from(on));
            }
            let mut rules: Vec<_> = node.lane_connections.iter().collect();
            rules.sort_unstable();
            let _ = write!(out, " {}", rules.len());
            for ((edge, lane), targets) in rules {
                assert!(
                    !targets.is_empty(),
                    "node {id} has a turn rule without a target"
                );
                let _ = write!(out, " {edge} {lane} {}", targets.len());
                for (to_edge, to_lane) in targets {
                    let _ = write!(out, " {to_edge} {to_lane}");
                }
            }
            out.push('\n');
        }
        let _ = writeln!(out, "edges {}", graph.edge_count());
        for id in 0..graph.edge_count() {
            let e = graph.edge(id);
            let _ = write!(
                out,
                "e {} {} {} {} {} {:x} {} {} {:x} {:x} {:x} {:x} {:x} {} {} {} {} {} {:x} {:x}",
                e.start_node,
                e.end_node,
                number_of(&TRANSIT_TYPES, e.primary_type),
                e.allowed_types,
                number_of(&EDGE_CLASSES, e.class),
                e.width.to_bits(),
                e.fwd_lanes,
                e.bkw_lanes,
                e.speed_limit.to_bits(),
                e.base_cost.to_bits(),
                e.physical_length.to_bits(),
                e.start_clip.to_bits(),
                e.end_clip.to_bits(),
                u8::from(e.no_building_spawn),
                u8::from(e.no_street_lights),
                number_of(&FRONTAGE, e.vehicle_frontage_access),
                e.sidewalks.bits(),
                e.parking.code(),
                e.sidewalk_widths.on_lateral(false).to_bits(),
                e.sidewalk_widths.on_lateral(true).to_bits(),
            );
            for points in [&e.geometry, &e.physical_geometry] {
                let _ = write!(out, " {}", points.len());
                for &p in points {
                    bits(&mut out, p);
                }
            }
            // deleted; the median's style (0 for none) and width; the pocket's codes; the
            // ring's centre and radius after a 1, or a 0
            let (style, width) = e.median.map_or((0, 0.0), |m| (m.style as i32, m.width_m));
            let (pocket_end, pocket_roles) = RoadPocket::codes(e.pocket);
            let _ = write!(
                out,
                " {} {style} {:x} {pocket_end} {pocket_roles}",
                u8::from(e.deleted),
                width.to_bits()
            );
            match e.roundabout {
                Some(ring) => {
                    let _ = write!(
                        out,
                        " 1 {:x} {:x} {:x}",
                        ring.centre.x.to_bits(),
                        ring.centre.y.to_bits(),
                        ring.radius_m.to_bits()
                    );
                }
                None => out.push_str(" 0"),
            }
            // gravel, after a 1, or nothing: the files written before `ROAD-148` hold none
            if e.gravel {
                out.push_str(" 1");
            }
            out.push('\n');
        }
        std::fs::write(path, out)
    }

    /// Reads the roads a [`Self::write`] wrote to `path`: the same node and edge records under
    /// the same ids, with the graph's indices as its own calls build them. Panics on a file
    /// that is not one. `O(graph)`.
    pub fn read(path: &Path) -> std::io::Result<CityRoads> {
        Ok(CityRoads::parse(&std::fs::read_to_string(path)?))
    }

    /// The roads of the text of a file [`Self::write`] wrote, as [`Self::read`] reads them: a
    /// file a test holds in its source (the zoned town of the review, round B). Panics on a text
    /// that is not one. `O(graph)`.
    pub fn parse(text: &str) -> CityRoads {
        let mut lines = text.lines();
        assert_eq!(lines.next(), Some(HEADER), "a file of city roads");
        let mut line = || lines.next().expect("a file of city roads, whole");
        // the numbers of one line after its first word, decimal or by bits
        fn numbers<'a>(line: &'a str, word: &str) -> impl Iterator<Item = &'a str> {
            let mut tokens = line.split_whitespace();
            assert_eq!(tokens.next(), Some(word), "a line of city roads");
            tokens
        }
        fn whole<T: std::str::FromStr>(tokens: &mut dyn Iterator<Item = &str>) -> T {
            let token = tokens.next().expect("a number");
            token.parse().ok().expect("a number")
        }
        fn real(tokens: &mut dyn Iterator<Item = &str>) -> f32 {
            let token = tokens.next().expect("a number by its bits");
            f32::from_bits(u32::from_str_radix(token, 16).expect("a number by its bits"))
        }
        fn place(tokens: &mut dyn Iterator<Item = &str>) -> Vector3 {
            Vector3::new(real(tokens), real(tokens), real(tokens))
        }

        let mut tokens = numbers(line(), "world");
        let mut w = || whole::<i64>(&mut tokens);
        let world = WorldFrame {
            origin: [w(), w()],
            far: [w(), w()],
        };
        let mut graph = RegionGraph::new();
        let nodes: usize = whole(&mut numbers(line(), "nodes"));
        for _ in 0..nodes {
            let mut t = numbers(line(), "n");
            let t: &mut dyn Iterator<Item = &str> = &mut t;
            let node_type = NODE_TYPES[whole::<usize>(t)];
            let id = graph.add_node(place(t), node_type);
            for _ in 0..whole::<usize>(t) {
                let edge = whole(t);
                graph.set_crosswalk_override(id, edge, whole::<u8>(t) != 0);
            }
            for _ in 0..whole::<usize>(t) {
                let (edge, lane): (usize, i8) = (whole(t), whole(t));
                for _ in 0..whole::<usize>(t) {
                    graph.add_lane_connection(id, edge, lane, whole(t), whole(t));
                }
            }
        }
        let edges: usize = whole(&mut numbers(line(), "edges"));
        for _ in 0..edges {
            let mut t = numbers(line(), "e");
            let t: &mut dyn Iterator<Item = &str> = &mut t;
            // every field is named, so a new one cannot be left out
            let mut edge = Edge {
                start_node: whole(t),
                end_node: whole(t),
                primary_type: TRANSIT_TYPES[whole::<usize>(t)],
                allowed_types: whole(t),
                class: EDGE_CLASSES[whole::<usize>(t)],
                width: real(t),
                fwd_lanes: whole(t),
                bkw_lanes: whole(t),
                speed_limit: real(t),
                base_cost: real(t),
                physical_length: real(t),
                start_clip: real(t),
                end_clip: real(t),
                geometry: Vec::new(),
                physical_geometry: Vec::new(),
                deleted: false,
                no_building_spawn: whole::<u8>(t) != 0,
                no_street_lights: whole::<u8>(t) != 0,
                gravel: false,
                vehicle_frontage_access: FRONTAGE[whole::<usize>(t)],
                median: None,
                parking: RoadParking::NONE,
                pocket: None,
                sidewalks: SidewalkSides::NONE,
                sidewalk_widths: SidewalkWidths::DEFAULT,
                roundabout: None,
            };
            edge.sidewalks = SidewalkSides::from_bits(whole(t)).expect("sidewalk sides");
            edge.parking = RoadParking::from_code(whole(t)).expect("parking lanes");
            edge.sidewalk_widths = SidewalkWidths::new(real(t), real(t)).expect("sidewalk widths");
            for physical in [false, true] {
                let count: usize = whole(t);
                let points: Vec<Vector3> = (0..count).map(|_| place(t)).collect();
                if physical {
                    edge.physical_geometry = points;
                } else {
                    edge.geometry = points;
                }
            }
            let deleted = whole::<u8>(t) != 0;
            let (style, width) = (whole::<i32>(t), real(t));
            edge.median = MedianStyle::from_code(style).map(|style| RoadMedian {
                style,
                width_m: width,
            });
            edge.pocket = RoadPocket::from_codes(whole(t), whole(t)).expect("a turn pocket");
            if whole::<u8>(t) != 0 {
                edge.roundabout = Some(RoundaboutRing {
                    centre: godot::prelude::Vector2::new(real(t), real(t)),
                    radius_m: real(t),
                });
            }
            edge.gravel = t.next().is_some();
            let id = graph.add_edge(edge);
            if deleted {
                graph.delete_edge_locally(id);
            }
        }
        CityRoads { graph, world }
    }

    /// Whether `other` holds the same node and edge records under the same ids, every number
    /// by its bits. `O(graph)`.
    pub fn same_records(&self, other: &CityRoads) -> bool {
        let same_place = |a: Vector3, b: Vector3| {
            [a.x, a.y, a.z].map(f32::to_bits) == [b.x, b.y, b.z].map(f32::to_bits)
        };
        let same_line = |a: &[Vector3], b: &[Vector3]| {
            a.len() == b.len() && a.iter().zip(b).all(|(&a, &b)| same_place(a, b))
        };
        let (a, b) = (&self.graph, &other.graph);
        self.world == other.world
            && a.node_count() == b.node_count()
            && a.edge_count() == b.edge_count()
            && (0..a.node_count() as u32).all(|id| {
                let (m, n) = (a.node(id), b.node(id));
                m.node_type == n.node_type
                    && same_place(m.pos, n.pos)
                    && m.lane_connections == n.lane_connections
                    && m.crosswalk_overrides == n.crosswalk_overrides
            })
            && (0..a.edge_count()).all(|id| {
                let (e, f) = (a.edge(id), b.edge(id));
                let reals = |e: &Edge| {
                    [
                        e.width,
                        e.speed_limit,
                        e.base_cost,
                        e.physical_length,
                        e.start_clip,
                        e.end_clip,
                    ]
                    .map(f32::to_bits)
                };
                (e.start_node, e.end_node, e.primary_type, e.allowed_types)
                    == (f.start_node, f.end_node, f.primary_type, f.allowed_types)
                    && (e.class, e.fwd_lanes, e.bkw_lanes, e.deleted)
                        == (f.class, f.fwd_lanes, f.bkw_lanes, f.deleted)
                    && reals(e) == reals(f)
                    && (e.no_building_spawn, e.no_street_lights, e.gravel)
                        == (f.no_building_spawn, f.no_street_lights, f.gravel)
                    && e.vehicle_frontage_access == f.vehicle_frontage_access
                    && (e.median, e.parking, e.pocket) == (f.median, f.parking, f.pocket)
                    && (e.sidewalks, e.sidewalk_widths) == (f.sidewalks, f.sidewalk_widths)
                    && e.roundabout == f.roundabout
                    && same_line(&e.geometry, &f.geometry)
                    && same_line(&e.physical_geometry, &f.physical_geometry)
            })
    }
}

/// Lays a road graph out as an edit does: the adjacency, every junction's clips and the
/// profile finalizer over every node. The roadbed's test fixtures do the same
/// (`roadbed::fixtures::finalize`, which only tests reach). `O(graph)`.
pub fn lay_out(graph: &mut RegionGraph) {
    graph.rebuild_adjacency_list();
    graph.rebuild_intersection_clips();
    let nodes: HashSet<u32> = (0..graph.node_count() as u32).collect();
    graph.finalize_junction_endpoint_profiles(&nodes, None, &mut HashSet::new());
}

/// The roadbed's half of one road edit, as a commit makes it: every edge whose record differs
/// between `before` and `graph` (both laid out) and its end nodes are marked, and `roadbed`
/// compiles the pieces of the marked records and installs them. Returns what an undo swaps
/// back ([`RoadbedSystem::restore`]). The roadbed's record of rebuilt owners is left for the
/// caller to take. `O(edges)` to find the changed records, then the roadbed's own cost.
pub fn commit_roads(
    before: &RegionGraph,
    graph: &RegionGraph,
    roadbed: &mut RoadbedSystem,
) -> RoadbedRestore {
    for edge in 0..graph.edge_count() {
        let now = graph.edge(edge);
        let was = before.get_edge(edge);
        let same = was.is_some_and(|was| {
            was.deleted == now.deleted
                && was.start_node == now.start_node
                && was.end_node == now.end_node
                && was.class == now.class
                && was.geometry == now.geometry
                && was.physical_geometry == now.physical_geometry
                && was.start_clip == now.start_clip
                && was.end_clip == now.end_clip
        });
        if same {
            continue;
        }
        roadbed.mark_edge_dirty(edge);
        for record in [Some(now), was].into_iter().flatten() {
            for node in [record.start_node, record.end_node] {
                roadbed.mark_node_dirty(graph.get_valid_node(node));
                roadbed.mark_node_dirty(node);
            }
        }
    }
    let delta = roadbed.compile_delta(graph);
    roadbed.install(&delta).1
}

/// A world wide enough for a copy of the city beside it, on the same cell lines, and how far
/// east of the city the copy stands, in metres: the city's width and two world cells, in whole
/// cells.
pub fn wide_world(frame: WorldFrame) -> (WorldFrame, f32) {
    let width = frame.far[0] - frame.origin[0];
    let shift = ((width / 512_000 + 2) * 512) as f32;
    let world = WorldFrame {
        origin: frame.origin,
        far: [frame.far[0] + (shift as i64) * 1000, frame.far[1]],
    };
    (world, shift)
}

/// The city's road graph with its far half removed (`scale` 0), as it is (1) or doubled (2):
/// the copy stands `shift` metres east of the city. Node and edge ids of the city's own roads
/// are the same in all three. `O(graph)`.
pub fn city_variant(city: &RegionGraph, scale: u32, shift: f32) -> RegionGraph {
    let mut graph = city.clone();
    let live = |graph: &RegionGraph, edge: usize| graph.get_edge(edge).is_some_and(|e| !e.deleted);
    let xs: Vec<f32> = (0..city.edge_count())
        .filter(|&edge| live(city, edge))
        .map(|edge| city.edge(edge).geometry[0].x)
        .collect();
    let (least, greatest) = xs
        .iter()
        .fold((f32::MAX, f32::MIN), |(lo, hi), &x| (lo.min(x), hi.max(x)));
    match scale {
        0 => {
            let middle = (least + greatest) / 2.0;
            for edge in 0..city.edge_count() {
                let far = |p: &Vector3| p.x > middle;
                if live(city, edge) && city.edge(edge).geometry.iter().all(far) {
                    graph.delete_edge_locally(edge);
                }
            }
        }
        2 => {
            let count = city.node_count() as u32;
            for node in 0..count {
                let n = city.node(node);
                let mut pos = n.pos;
                pos.x += shift;
                graph.add_node(pos, n.node_type);
            }
            for edge in 0..city.edge_count() {
                if !live(city, edge) {
                    continue;
                }
                let mut copy = city.edge(edge).clone();
                copy.start_node = city.get_valid_node(copy.start_node) + count;
                copy.end_node = city.get_valid_node(copy.end_node) + count;
                for p in copy
                    .geometry
                    .iter_mut()
                    .chain(copy.physical_geometry.iter_mut())
                {
                    p.x += shift;
                }
                graph.add_edge(copy);
            }
        }
        _ => {}
    }
    graph
}

/// Splits `edge` in the middle of its control segment `segment`, at a new node, which is
/// returned. The first half keeps the edge's id (`split_edge_graph`).
pub fn split(graph: &mut RegionGraph, edge: usize, segment: usize) -> u32 {
    let geometry = &graph.edge(edge).geometry;
    let at = (geometry[segment] + geometry[segment + 1]) / 2.0;
    let node = graph.add_node(at, NodeType::Junction);
    split_edge_graph(graph, edge, segment, node, None).expect("a split clear of the ends");
    node
}

// A straight street of the kind of `like` between the nodes `near` and `far`.
fn street(graph: &mut RegionGraph, like: usize, near: u32, far: u32) {
    let (pa, pb) = (graph.node(near).pos, graph.node(far).pos);
    let mut street = graph.edge(like).clone();
    street.start_node = near;
    street.end_node = far;
    street.geometry = vec![pa, pb];
    street.physical_geometry = vec![pa, pb];
    street.pocket = None;
    graph.add_edge(street);
}

/// One street drawn into the benchmark city: the two edits of the locality check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CityStreet {
    /// A street from the middle of a road square across the land on its left to the next
    /// road: both roads split, the new street between the two new nodes. Inside the city it
    /// parts one closed block in two.
    Through,
    /// A street of 80 m out of the city's west edge into open land, from the middle of a road
    /// that runs north and south: the road split, the new street west from the new node.
    Out,
}

impl CityStreet {
    /// Draws the street at `edge` in `graph`'s records; the graph is not laid out. `None`,
    /// with the graph as it was, when the street cannot be drawn there: for
    /// [`CityStreet::Through`] no road lies between 30 m and 300 m away or the crossing is too
    /// near that road's end, for [`CityStreet::Out`] the road does not run north and south.
    /// `O(edges)` for the search of the road across, `O(1)` otherwise.
    pub fn draw(self, graph: &mut RegionGraph, edge: usize) -> Option<()> {
        let geometry = &graph.edge(edge).geometry;
        let segment = (geometry.len() - 1) / 2;
        let (a, b) = (geometry[segment], geometry[segment + 1]);
        match self {
            CityStreet::Through => {
                let from = (a + b) / 2.0;
                let (dx, dz) = (f64::from(b.x - a.x), f64::from(b.z - a.z));
                let length = dx.hypot(dz);
                let (nx, nz) = (-dz / length, dx / length);
                // the nearest crossing of the ray with another road: its distance, edge and
                // segment
                let mut hit: Option<(f64, usize, usize)> = None;
                for other in 0..graph.edge_count() {
                    let e = graph.edge(other);
                    if other == edge || e.deleted || e.primary_type != TransitType::Road {
                        continue;
                    }
                    for (index, pair) in e.geometry.windows(2).enumerate() {
                        let (px, pz) =
                            (f64::from(pair[0].x - from.x), f64::from(pair[0].z - from.z));
                        let (ex, ez) = (
                            f64::from(pair[1].x - pair[0].x),
                            f64::from(pair[1].z - pair[0].z),
                        );
                        let den = nx * ez - nz * ex;
                        if den.abs() < 1e-9 {
                            continue;
                        }
                        let t = (px * ez - pz * ex) / den;
                        let u = (px * nz - pz * nx) / den;
                        if (30.0..=300.0).contains(&t)
                            && (0.25..=0.75).contains(&u)
                            && hit.is_none_or(|h| t < h.0)
                        {
                            hit = Some((t, other, index));
                        }
                    }
                }
                let (_, other, index) = hit?;
                let near = split(graph, edge, segment);
                let far = split(graph, other, index);
                street(graph, edge, near, far);
            }
            CityStreet::Out => {
                if (a.x - b.x).abs() > 0.1 * (a.z - b.z).abs() {
                    return None;
                }
                let near = split(graph, edge, segment);
                let mut end = graph.node(near).pos;
                end.x -= 80.0;
                let far = graph.add_node(end, NodeType::Junction);
                street(graph, edge, near, far);
            }
        }
        Some(())
    }

    /// The live roads of `city` in the order in which the street is tried at them. For
    /// [`CityStreet::Through`]: nearest first to the middle of the half of the city that every
    /// background keeps (a quarter of the way from its west edge). For [`CityStreet::Out`]:
    /// the westmost first. Ties go to the smaller id. `O(E log E)`.
    pub fn candidates(self, city: &RegionGraph) -> Vec<usize> {
        let live = |edge: &usize| city.get_edge(*edge).is_some_and(|e| !e.deleted);
        let mut edges: Vec<usize> = (0..city.edge_count()).filter(live).collect();
        match self {
            CityStreet::Through => {
                let first = |edge: usize| city.edge(edge).geometry[0];
                let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
                for &edge in &edges {
                    let p = first(edge);
                    lo = [lo[0].min(p.x), lo[1].min(p.z)];
                    hi = [hi[0].max(p.x), hi[1].max(p.z)];
                }
                let middle = [lo[0] + (hi[0] - lo[0]) / 4.0, (lo[1] + hi[1]) / 2.0];
                let far = |edge: usize| {
                    let p = first(edge);
                    (p.x - middle[0]).hypot(p.z - middle[1])
                };
                edges.sort_by(|&a, &b| far(a).total_cmp(&far(b)).then(a.cmp(&b)));
            }
            CityStreet::Out => {
                let west = |edge: usize| {
                    let geometry = &city.edge(edge).geometry;
                    geometry.iter().map(|p| p.x).fold(f32::MIN, f32::max)
                };
                edges.sort_by(|&a, &b| west(a).total_cmp(&west(b)).then(a.cmp(&b)));
            }
        }
        edges
    }
}
