// SPDX-License-Identifier: GPL-3.0-or-later

//! The day's traffic of each road (`CIV-02`, `docs/economy.md`, "Noise"): the vehicles that drove
//! onto it, weighed by how loud their kind is, until the day's sweep takes the count.

use super::RegionGraph;
use std::sync::atomic::{AtomicU32, Ordering};

/// One count an edge slot. Vehicles are counted from the parallel movement pass; whole numbers
/// add up to the same whatever the order.
#[derive(Default)]
pub(super) struct EdgeTraffic(Vec<AtomicU32>);

impl EdgeTraffic {
    /// Cuts or extends the counts to `edges` slots, new ones at nothing.
    pub(super) fn resize(&mut self, edges: usize) {
        self.0.resize_with(edges, AtomicU32::default);
    }
}

impl Clone for EdgeTraffic {
    fn clone(&self) -> Self {
        let units = |count: &AtomicU32| AtomicU32::new(count.load(Ordering::Relaxed));
        Self(self.0.iter().map(units).collect())
    }
}

impl RegionGraph {
    /// Adds `units` to the day's traffic of `edge`; nothing for an edge the graph does not hold, as
    /// where lanes are ticked without their roads. One relaxed atomic addition.
    #[inline]
    pub fn count_traffic(&self, edge: usize, units: u32) {
        if let Some(count) = self.traffic.0.get(edge) {
            count.fetch_add(units, Ordering::Relaxed);
        }
    }

    /// The units counted on `edge` since the sweep last took them. O(1).
    pub fn traffic_units(&self, edge: usize) -> u32 {
        self.traffic.0[edge].load(Ordering::Relaxed)
    }

    /// Every edge slot's count, a hole's too, for a save. O(edges).
    pub fn traffic_counts(&self) -> impl Iterator<Item = u32> + '_ {
        (0..self.edges.len()).map(|edge| self.traffic_units(edge))
    }

    /// Puts a save's counts back, one an edge slot. O(edges).
    pub fn restore_traffic(&mut self, counts: impl ExactSizeIterator<Item = u32>) {
        assert_eq!(counts.len(), self.edges.len(), "one count an edge slot");
        self.traffic = EdgeTraffic(counts.map(AtomicU32::new).collect());
    }

    /// Takes the units counted on `edge`: the next vehicle starts a new day. O(1).
    pub(crate) fn take_traffic(&self, edge: usize) -> u32 {
        self.traffic.0[edge].swap(0, Ordering::Relaxed)
    }

    /// Starts the count of `edge` at nothing: called where a road takes an edge slot, a new one or
    /// a hole's. A road that goes keeps its count in the hole, which the sweep takes and never
    /// hears, so an edit that is refused or undone finds it again. O(1) amortised.
    pub(in crate::simulation::network) fn start_traffic(&mut self, edge: usize) {
        self.traffic.resize(self.edges.len());
        *self.traffic.0[edge].get_mut() = 0;
    }
}

#[cfg(test)]
mod tests {
    use crate::simulation::network::graph::{Edge, RegionGraph};
    use crate::simulation::network::topology::{dissolve_joint_graph, split_edge_graph};
    use crate::simulation::network::types::{NodeType, TransitFlags};
    use godot::prelude::Vector3;

    // A straight road along x through `xs`, an edge between each two, with 100 units on the first,
    // 200 on the second and so on.
    fn street(xs: &[f32]) -> (RegionGraph, Vec<u32>) {
        let mut graph = RegionGraph::new();
        let at = |x: f32| Vector3::new(x, 0.0, 0.0);
        let nodes: Vec<u32> = xs.iter().map(|&x| graph.add_node(at(x), NodeType::Junction)).collect();
        for (ends, xs) in nodes.windows(2).zip(xs.windows(2)) {
            let geometry = vec![at(xs[0]), at(xs[1])];
            let edge = graph.add_edge(Edge {
                start_node: ends[0],
                end_node: ends[1],
                allowed_types: TransitFlags::CAR,
                width: 7.0,
                fwd_lanes: 1,
                bkw_lanes: 1,
                speed_limit: 13.9,
                physical_length: xs[1] - xs[0],
                physical_geometry: geometry.clone(),
                geometry,
                ..Edge::default()
            });
            graph.count_traffic(edge, 100 * (edge as u32 + 1));
        }
        (graph, nodes)
    }

    fn counts(graph: &RegionGraph) -> Vec<u32> {
        graph.traffic_counts().collect()
    }

    #[test]
    fn a_split_leaves_the_count_on_the_first_half_and_its_undo_cuts_the_second() {
        let (mut graph, _) = street(&[0.0, 200.0]);
        let undo = graph.capture_full_undo();
        let middle = graph.add_node(Vector3::new(100.0, 0.0, 0.0), NodeType::Junction);
        let halves = split_edge_graph(&mut graph, 0, 0, middle, None).unwrap();
        assert_eq!((halves.new_edge_id, counts(&graph)), (1, vec![100, 0]));

        graph.count_traffic(0, 5);
        graph.count_traffic(1, 7);
        graph.restore_undo_delta_local(&undo);
        assert_eq!(counts(&graph), [105]);
        // The road built next takes the id again, and none of the seven units.
        let edge = graph.edge(0).clone();
        assert_eq!(graph.add_edge(edge), 1);
        assert_eq!(counts(&graph), [105, 0]);
    }

    #[test]
    fn a_join_keeps_the_count_of_the_road_that_stays() {
        let (mut graph, nodes) = street(&[0.0, 100.0, 200.0]);
        let undo = graph.capture_full_undo();
        let join = dissolve_joint_graph(&mut graph, nodes[1], 1, None).unwrap();
        assert_eq!((join.into, join.dropped, graph.traffic_units(0)), (0, 1, 100));
        // A split that takes the hole's slot starts there at nothing.
        let mut again = graph.clone();
        let middle = again.add_node(Vector3::new(50.0, 0.0, 0.0), NodeType::Junction);
        split_edge_graph(&mut again, 0, 0, middle, Some(1)).unwrap();
        assert_eq!(counts(&again), [100, 0]);
        // Undone, each of the two roads has what drove there before.
        graph.restore_undo_delta_local(&undo);
        assert_eq!(counts(&graph), [100, 200]);
    }

    #[test]
    fn an_undone_removal_brings_the_count_back() {
        let (mut graph, _) = street(&[0.0, 100.0, 200.0]);
        let undo = graph.capture_full_undo();
        graph.delete_edge_locally(0);
        graph.restore_undo_delta_local(&undo);
        assert_eq!(counts(&graph), [100, 200]);
    }
}
