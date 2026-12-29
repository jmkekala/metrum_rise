// SPDX-License-Identifier: GPL-3.0-or-later

//! Turn-aware customizable contraction hierarchy with allocation-free elimination-tree queries.

use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::types::TransitFlags;
use crate::simulation::pathing::cost::CostCalculator;
use crate::traffic_log;
use rayon::prelude::*;
use std::cell::RefCell;
#[cfg(test)]
use std::cmp::Ordering;
#[cfg(test)]
use std::collections::{BinaryHeap, HashMap};

mod bounds;
mod congestion;
mod layout;
mod order;
mod query;
mod sweep;
mod topology;
pub use bounds::CchCarCostBounds;
pub use congestion::RouteMetric;
pub(crate) use congestion::CongestionMetric;
use congestion::{CustomizeInputs, Selected};
use layout::{NodeSlices, VehicleTurns};
pub use query::buckets::{CchBucketSource, CchBuckets};
#[cfg(any(test, feature = "test-support"))]
pub use query::restricted::{
    RESTRICTED_BATCH_LANES, RestrictedBatchScratch, RestrictedScratch, RestrictedTargets,
};
pub use query::{CchPathScratch, CchQueryScratch};
pub use sweep::CchCostsFrom;

thread_local! {
    static OWNED_PATH_SCRATCH: RefCell<CchPathScratch> = RefCell::default();
}

/// An undirected filled edge; each metric stores its two directions separately.
#[derive(Clone, Debug)]
pub struct CchShortcut {
    /// Lower-ranked arrival state.
    pub low: u32,
    /// Higher-ranked arrival state.
    pub high: u32,
}

#[derive(Clone, Copy)]
struct Departure {
    target: u32,
    edge: usize,
    flags: u8,
    // Along the edge's geometry (start to end): which directed weight a congested seed reads.
    forward: bool,
}
struct BaseArc {
    arc: usize,
    edge: usize,
    flags: u8,
    vehicle_turn: bool,
    forward: bool,
}
#[derive(Clone, Copy)]
struct Witness {
    left: usize,
    right: usize,
    edge: usize,
}
impl Default for Witness {
    fn default() -> Self {
        Self {
            left: usize::MAX,
            right: usize::MAX,
            edge: usize::MAX,
        }
    }
}
/// The metres of a route: what it adds up beside its cost, and never chooses by.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RouteMetres {
    /// Along the roads: a vehicle's whole way, a walker's along the walking lanes.
    pub road_m: f32,
    /// On foot, over the junctions (`ROAD-154`): half of each road's at both its ends, so a route
    /// lacks the halves of the roads it comes from and leaves on. 0 for vehicles.
    pub junction_m: f32,
}

impl RouteMetres {
    /// A walker's metres on road `edge`. O(1).
    pub fn on_foot(graph: &RegionGraph, edge: usize) -> Self {
        let metres = graph.foot_metres(edge);
        Self {
            road_m: metres.lane_m,
            junction_m: 0.5 * (metres.junction_m[0] + metres.junction_m[1]),
        }
    }
}

impl std::ops::Add for RouteMetres {
    type Output = Self;
    #[inline(always)]
    fn add(self, other: Self) -> Self {
        Self {
            road_m: self.road_m + other.road_m,
            junction_m: self.junction_m + other.junction_m,
        }
    }
}

struct Metric {
    mask: u8,
    costs: Vec<f32>,
    metres: Vec<RouteMetres>,
    witnesses: Vec<Witness>,
}
impl Metric {
    fn empty(mask: u8, arcs: usize) -> Self {
        Self {
            mask,
            costs: vec![f32::INFINITY; arcs],
            metres: vec![RouteMetres::default(); arcs],
            witnesses: vec![Witness::default(); arcs],
        }
    }

    // Base transitions, then lower triangles in their fixed order: every metric, free flow or
    // congested, customizes through here, so equal base costs give equal bits. `base` gives a
    // transition's cost and metres. O(base arcs + triangles); allocation-free.
    fn customize(
        &mut self,
        inputs: &CustomizeInputs,
        base: impl Fn(&BaseArc) -> (f32, RouteMetres),
    ) {
        self.costs.fill(f32::INFINITY);
        self.metres.fill(RouteMetres::default());
        self.witnesses.fill(Witness::default());
        for arc in &inputs.base_arcs {
            if arc.flags & self.mask == 0 || (!arc.vehicle_turn && self.mask != TransitFlags::FOOT)
            {
                continue;
            }
            let (cost, metres) = base(arc);
            if cost < self.costs[arc.arc] {
                self.costs[arc.arc] = cost;
                self.metres[arc.arc] = metres;
                self.witnesses[arc.arc].edge = arc.edge;
            }
        }
        // For u < v < w, update v→w via v→u→w, and w→v via w→u→v.
        // Children have lower low-endpoint ranks and cannot change after this step.
        for &[uv, uw, vw] in &inputs.triangles {
            for (target, left, right) in [
                (vw * 2, uv * 2 + 1, uw * 2),
                (vw * 2 + 1, uw * 2 + 1, uv * 2),
            ] {
                let cost = self.costs[left] + self.costs[right];
                if cost < self.costs[target] {
                    self.costs[target] = cost;
                    self.metres[target] = self.metres[left] + self.metres[right];
                    self.witnesses[target] = Witness {
                        left,
                        right,
                        edge: usize::MAX,
                    };
                }
            }
        }
    }
}

// A vehicle's metres on a road of `length_m`.
fn along_road(length_m: f32) -> RouteMetres {
    RouteMetres {
        road_m: length_m,
        junction_m: 0.0,
    }
}

/// A hierarchy over road nodes and explicit arrival states at restricted junctions.
/// Unrestricted arrivals are equivalent: their future legal transitions are identical.
/// Splitting only restricted nodes is an exact quotient of the directed-edge graph.
pub struct CchGraph {
    /// Metric-independent filled edges, in deterministic construction order.
    pub shortcuts: Vec<CchShortcut>,
    /// Changes on every rebuild, invalidating worker-local and shared route caches.
    pub build_generation: u32,
    /// Changes after customization, invalidating cached network costs.
    pub metric_revision: u64,
    /// Changes when a car-congestion metric is adopted (`TRAFFIC-17`). Only retained route
    /// sweeps read it; no economy cache does.
    pub congestion_revision: u64,
    up: NodeSlices<(u32, usize)>,
    parent: Vec<u32>,
    states: NodeSlices<u32>,
    // Arrival edge of each state; MAX for a node's single unrestricted state.
    arrival_edges: Vec<usize>,
    departures: NodeSlices<Departure>,
    // Most states one kept endpoint sweep can hold (`query::retained_chain_bound`), set by the build.
    retained_chain: usize,
    turns: VehicleTurns,
    inputs: std::sync::Arc<CustomizeInputs>,
    // Cost and metres per base edge, for vehicles.
    base_metric: Vec<(f32, RouteMetres)>,
    // The same for walkers: walking-pace cost, and metres along the walking lanes and over the
    // junctions (`RegionGraph::foot_metres`).
    base_walk: Vec<(f32, RouteMetres)>,
    profiles: Vec<Metric>,
    // The adopted car-congestion metric (`TRAFFIC-17`, `congestion`), if any.
    congested: Option<CongestionMetric>,
    profile_for_mask: [u8; 256],
    node_order: Vec<u32>,
}

impl CchGraph {
    /// Creates an unbuilt hierarchy with no routes between distinct nodes.
    pub fn new(nodes: usize) -> Self {
        Self {
            shortcuts: Vec::new(),
            build_generation: 0,
            metric_revision: 0,
            congestion_revision: 0,
            up: NodeSlices::empty(0),
            parent: Vec::new(),
            states: NodeSlices::empty(nodes),
            arrival_edges: Vec::new(),
            departures: NodeSlices::empty(nodes),
            retained_chain: 0,
            turns: VehicleTurns::empty(nodes),
            inputs: std::sync::Arc::new(CustomizeInputs {
                base_arcs: Vec::new(),
                triangles: Vec::new(),
                lengths: Vec::new(),
            }),
            base_metric: Vec::new(),
            base_walk: Vec::new(),
            profiles: Vec::new(),
            congested: None,
            profile_for_mask: [0; 256],
            node_order: Vec::new(),
        }
    }

    /// Recomputes directed metrics in O(profiles × (base transitions + lower triangles)).
    /// Independent profiles run with Rayon. Customization allocates no per-arc storage.
    pub fn customize(&mut self, graph: &RegionGraph) {
        // A caller outside every pool customizes in the shared one (CODE-17).
        crate::thread_pools::install(|| self.customize_in_pool(graph));
    }

    fn customize_in_pool(&mut self, graph: &RegionGraph) {
        self.metric_revision = self.metric_revision.wrapping_add(1);
        self.base_metric
            .par_iter_mut()
            .zip(self.base_walk.par_iter_mut())
            .zip(graph.edges().par_iter().enumerate())
            .for_each(|((metric, walk), (id, edge))| {
                *metric = (edge.base_cost, along_road(edge.physical_length));
                *walk = (
                    CostCalculator::walk_cost_s(edge),
                    RouteMetres::on_foot(graph, id),
                );
            });
        let (inputs, base_metric, base_walk) = (&*self.inputs, &self.base_metric, &self.base_walk);
        self.profiles.par_iter_mut().for_each(|metric| {
            // Walkers go at walking pace whatever the road's speed limit (TRAFFIC-05).
            let walk = metric.mask == TransitFlags::FOOT;
            let edges = if walk { base_walk } else { base_metric };
            metric.customize(inputs, |base| edges[base.edge]);
        });
    }

    fn is_turn_allowed(&self, node: u32, incoming: usize, outgoing: usize, mask: u8) -> bool {
        mask == TransitFlags::FOOT
            || incoming == usize::MAX
            || outgoing == usize::MAX
            || self.turns.permits(node, incoming, outgoing)
    }

    /// Returns whether a vehicle turn from `in_edge` to `out_edge` at `node` is permitted
    /// under the lane builder's connector rules.
    ///
    /// - If the node has **no** user-defined vehicle connections (lane_idx ≠ ±100) the
    ///   junction is open: every turn is allowed except a U-turn, which only a dead end
    ///   permits (see [`RegionGraph::open_node_allows_u_turn`]).
    /// - If **any** user vehicle connection exists anywhere on the node, the entire node
    ///   enters whitelist mode: only explicitly listed turns are permitted; all others
    ///   are blocked regardless of which arm they come from.
    ///
    /// Pedestrian entries (`RegionGraph::is_vehicle_turn_rule`) are always ignored so that
    /// sidewalk and footpath connections do not accidentally engage whitelist mode.
    fn vehicle_turn_allowed(
        graph: &RegionGraph,
        node: u32,
        in_edge: usize,
        out_edge: usize,
    ) -> bool {
        // Global whitelist: if the node has any user vehicle connection, all unspecified
        // turns are blocked. Otherwise only the U-turn depends on the node.
        if !Self::node_has_vehicle_whitelist(graph, node) {
            return in_edge != out_edge || graph.open_node_allows_u_turn(node);
        }
        // Whitelist mode: check explicit vehicle turns only.
        for (&(e_from, lane_idx), targets) in &graph.node(node).lane_connections {
            if e_from == in_edge
                && graph.is_vehicle_turn_rule(e_from, lane_idx)
                && targets.iter().any(|&(e_to, _)| e_to == out_edge)
            {
                traffic_log!(
                    "[TURN_ALLOWED] in_edge={in_edge} out_edge={out_edge} -> TRUE (explicit connection)"
                );
                return true;
            }
        }
        traffic_log!(
            "[TURN_BLOCKED] in_edge={in_edge} out_edge={out_edge} (whitelist active, no match)"
        );
        false
    }

    fn node_has_vehicle_whitelist(graph: &RegionGraph, node: u32) -> bool {
        graph
            .node(node)
            .lane_connections
            .keys()
            .any(|&(edge_idx, lane_idx)| graph.is_vehicle_turn_rule(edge_idx, lane_idx))
    }

    /// Returns `true` if every turn in `path` is permitted under the current vehicle
    /// restrictions, including the turn from `from_edge` at the first node and onto `to_edge`
    /// at the last node; `usize::MAX` leaves that trip end unconstrained. A single-node path
    /// checks the direct turn between the two ends. Pedestrian trips validate lane connectors
    /// separately. Paths where consecutive edge IDs cannot be resolved are skipped (treated
    /// as open).
    ///
    /// Complexity: O(path.len() × node_degree) — cheap for typical city paths.
    pub fn path_has_valid_vehicle_turns(
        path: &[u32],
        from_edge: usize,
        to_edge: usize,
        graph: &RegionGraph,
    ) -> bool {
        let Some(last) = path.len().checked_sub(1) else {
            return true;
        };
        let mut incoming = Some(from_edge);
        for (i, &node) in path.iter().enumerate() {
            let outgoing = if i == last {
                Some(to_edge)
            } else {
                graph.get_edge_between_nodes(node, path[i + 1])
            };
            if let (Some(in_e), Some(out_e)) = (incoming, outgoing)
                && in_e != usize::MAX
                && out_e != usize::MAX
                && !Self::vehicle_turn_allowed(graph, node, in_e, out_e)
            {
                return false;
            }
            incoming = outgoing;
        }
        true
    }
}

#[cfg(any(test, feature = "test-support"))]
impl CchGraph {
    /// Arrival states and filled arcs, reported by hierarchy-size benchmarks.
    pub fn size(&self) -> (usize, usize) {
        (self.parent.len(), self.shortcuts.len())
    }
}

#[cfg(test)]
#[derive(Copy, Clone, Debug)]
struct CchState {
    cost: f32,
    node: u32,
    incoming_edge: usize,
}

#[cfg(test)]
impl Eq for CchState {}

#[cfg(test)]
impl PartialEq for CchState {
    fn eq(&self, other: &Self) -> bool {
        self.cost.to_bits() == other.cost.to_bits()
            && self.node == other.node
            && self.incoming_edge == other.incoming_edge
    }
}

#[cfg(test)]
impl Ord for CchState {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .cost
            .total_cmp(&self.cost)
            .then_with(|| other.node.cmp(&self.node))
            .then_with(|| other.incoming_edge.cmp(&self.incoming_edge))
    }
}

#[cfg(test)]
impl PartialOrd for CchState {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[cfg(test)]
mod metric_tests;
#[cfg(test)]
mod ordering_tests;
#[cfg(test)]
mod state_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::network::graph::{Edge, Node, RegionGraph};
    use crate::simulation::network::types::{EdgeClass, NodeType, TransitFlags, TransitType};
    use godot::prelude::Vector3;
    use std::collections::HashMap;

    fn setup_test_graph() -> RegionGraph {
        let mut graph = RegionGraph::new();

        let nodes = vec![
            Node {
                pos: Vector3::new(0.0, 0.0, 0.0),
                node_type: NodeType::Junction,
                lane_connections: HashMap::new(),
                crosswalk_overrides: HashMap::new(),
                retired: false,
                turning_circle: None,
            },
            Node {
                pos: Vector3::new(600.0, 0.0, 0.0),
                node_type: NodeType::Junction,
                lane_connections: HashMap::new(),
                crosswalk_overrides: HashMap::new(),
                retired: false,
                turning_circle: None,
            },
            Node {
                pos: Vector3::new(1200.0, 0.0, 0.0),
                node_type: NodeType::Junction,
                lane_connections: HashMap::new(),
                crosswalk_overrides: HashMap::new(),
                retired: false,
                turning_circle: None,
            },
            Node {
                pos: Vector3::new(600.0, 0.0, 600.0),
                node_type: NodeType::Junction,
                lane_connections: HashMap::new(),
                crosswalk_overrides: HashMap::new(),
                retired: false,
                turning_circle: None,
            },
        ];

        let edge_defaults = Edge {
            sidewalk_widths: crate::simulation::network::graph::SidewalkWidths::DEFAULT,
            parking: Default::default(),
            start_node: 0,
            end_node: 0,
            primary_type: TransitType::Road,
            allowed_types: TransitFlags::CAR,
            width: 10.0,
            fwd_lanes: 1,
            bkw_lanes: 1,
            speed_limit: 20.0,
            base_cost: 30.0,
            physical_length: 600.0,
            start_clip: 0.0,
            end_clip: 0.0,
            geometry: Vec::new(),
            physical_geometry: Vec::new(),
            class: EdgeClass::Standard,
            deleted: false,
            no_building_spawn: false,
            no_street_lights: false,
            gravel: false,
            vehicle_frontage_access:
                crate::simulation::network::types::VehicleFrontageAccess::BothSides,
            median: None,
            pocket: None,
            sidewalks: crate::simulation::network::graph::SidewalkSides::NONE,
            roundabout: None,
        };

        let edges = vec![
            Edge {
                start_node: 0,
                end_node: 1,
                physical_length: 600.0,
                ..edge_defaults.clone()
            }, // 0
            Edge {
                start_node: 1,
                end_node: 2,
                physical_length: 600.0,
                ..edge_defaults.clone()
            }, // 1
            Edge {
                start_node: 0,
                end_node: 3,
                physical_length: 600.0,
                base_cost: 10.0,
                ..edge_defaults.clone()
            }, // 2
            Edge {
                start_node: 3,
                end_node: 2,
                physical_length: 600.0,
                base_cost: 10.0,
                ..edge_defaults.clone()
            }, // 3
        ];

        graph.set_nodes_edges_for_test(nodes, edges);
        graph.rebuild_adjacency_list();
        graph
    }

    #[test]
    fn test_cch_pathfinding() {
        let graph = setup_test_graph();
        let cch = CchGraph::build(&graph);
        let path_opt = cch.find_path(0, 2, usize::MAX, usize::MAX, &graph, TransitFlags::CAR);
        assert!(path_opt.is_some());
        let (cost, _dist, sequence) = path_opt.unwrap();
        // Base cost of path 0->3->2 is 10 + 10 = 20.
        assert_eq!(cost, 20.0);
        assert_eq!(sequence, vec![0, 3, 2]);
    }
}
