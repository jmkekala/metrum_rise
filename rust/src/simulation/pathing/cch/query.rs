// SPDX-License-Identifier: GPL-3.0-or-later

//! Heap-free topological queries over unions of elimination-tree ancestor chains.

use super::*;

pub(super) mod buckets;
#[cfg(test)]
pub(super) mod restricted;

#[derive(Clone, Copy, Debug)]
struct Label {
    epoch: u64,
    cost: f32,
    distance: f32,
    arc: usize,
    previous: u32,
    seed_edge: usize,
}
impl Default for Label {
    fn default() -> Self {
        Self {
            epoch: 0,
            cost: f32::INFINITY,
            distance: 0.0,
            arc: usize::MAX,
            previous: u32::MAX,
            seed_edge: usize::MAX,
        }
    }
}
#[derive(Debug, Default)]
struct SearchData {
    epoch: u64,
    records: Vec<Label>,
    order: Vec<u32>,
}
impl SearchData {
    fn clear(&mut self) {
        self.order.clear();
        self.epoch = self.epoch.wrapping_add(1);
        if self.epoch == 0 {
            self.records.fill(Label::default());
            self.epoch = 1;
        }
    }
    fn ancestors(&mut self, mut node: u32, parents: &[u32]) {
        while node != u32::MAX && self.records[node as usize].epoch != self.epoch {
            self.records[node as usize] = Label {
                epoch: self.epoch,
                ..Label::default()
            };
            self.order.push(node);
            node = parents[node as usize];
        }
    }
    fn seed(&mut self, node: u32, cost: f32, distance: f32, edge: usize, parents: &[u32]) {
        self.ancestors(node, parents);
        if cost < self.records[node as usize].cost {
            self.records[node as usize] = Label {
                epoch: self.epoch,
                cost,
                distance,
                seed_edge: edge,
                ..Label::default()
            };
        }
    }
    fn prepare(&mut self, size: usize) {
        self.records.resize(size, Label::default());
        self.order.clear();
        self.order.reserve(size);
    }
    fn empty_like(&self) -> Self {
        let mut result = Self::default();
        result.prepare(self.records.len());
        result
    }
}

/// Reusable dense labels and ancestor lists; prepared queries allocate no search storage.
#[derive(Debug, Default)]
pub(crate) struct CchQueryScratch {
    revision: Option<(u32, usize)>,
    fwd_data: SearchData,
    bwd_data: SearchData,
    // The two sweeps depend on only one endpoint each. Retain their exact labels and
    // witnesses until that endpoint, turn context, mode or frozen metric changes.
    fwd_key: Option<SweepKey>,
    bwd_key: Option<SweepKey>,
}
// The metric's (congested, revision) key, the mode, the endpoint and its turn context.
type SweepKey = ((bool, u64), u8, u32, usize);
impl Clone for CchQueryScratch {
    fn clone(&self) -> Self {
        Self {
            revision: self.revision,
            fwd_data: self.fwd_data.empty_like(),
            bwd_data: self.bwd_data.empty_like(),
            fwd_key: None,
            bwd_key: None,
        }
    }
}
impl CchQueryScratch {
    /// Allocates O(arrival states) worker storage only when the hierarchy changes.
    pub(crate) fn prepare(&mut self, cch: &CchGraph, _graph: &RegionGraph) {
        let revision = (cch.build_generation, cch.parent.len());
        if self.revision == Some(revision) {
            return;
        }
        self.fwd_data.prepare(cch.parent.len());
        self.bwd_data.prepare(cch.parent.len());
        self.fwd_key = None;
        self.bwd_key = None;
        self.revision = Some(revision);
    }
}

/// Query and reconstruction buffers for borrowed path results.
#[derive(Debug, Default)]
pub(crate) struct CchPathScratch {
    query: CchQueryScratch,
    edges: Vec<usize>,
    shortcuts: Vec<usize>,
    nodes: Vec<u32>,
}
impl CchPathScratch {
    /// Borrows the last reconstructed road-node path.
    pub(crate) fn nodes(&self) -> &[u32] {
        &self.nodes
    }
    /// Reuses the search buffers without changing the last reconstructed path.
    pub(crate) fn query(&mut self) -> &mut CchQueryScratch {
        &mut self.query
    }
    /// Reserves O(states + road edges) search and unpacking storage per topology.
    pub(crate) fn prepare(&mut self, cch: &CchGraph, graph: &RegionGraph) {
        self.query.prepare(cch, graph);
        let bound = 2 * graph.edge_count() + 2 * graph.node_count() + 1;
        for values in [&mut self.edges, &mut self.shortcuts] {
            if values.capacity() < bound {
                values.reserve(bound - values.len());
            }
        }
        if self.nodes.capacity() < bound + 1 {
            self.nodes.reserve(bound + 1 - self.nodes.len());
        }
    }
}

impl CchGraph {
    // `first_hop` restricts the edges a route may leave `start` on (a car's lane reaches only
    // some of them): the origin is then seeded per accepted departure, as a restricted origin.
    // `weights`, a congested query's directed edge weights, price those departures.
    fn seed_source(
        &self,
        start: u32,
        incoming: usize,
        mask: u8,
        data: &mut SearchData,
        first_hop: Option<&dyn Fn(usize) -> bool>,
        weights: Option<&[f32]>,
    ) {
        if first_hop.is_none() && !self.turns.restricted[start as usize] {
            data.seed(
                self.states[start as usize][0],
                0.0,
                0.0,
                usize::MAX,
                &self.parent,
            );
        } else {
            for departure in &self.departures[start as usize] {
                if departure.flags & mask != 0
                    && first_hop.is_none_or(|first_hop| first_hop(departure.edge))
                    && self.is_turn_allowed(start, incoming, departure.edge, mask)
                {
                    let (mut cost, distance) = self.base_metric[departure.edge];
                    if mask == TransitFlags::FOOT {
                        cost = self.base_walk[departure.edge];
                    } else if let Some(weights) = weights {
                        cost = weights[2 * departure.edge + usize::from(!departure.forward)];
                    }
                    data.seed(
                        departure.target,
                        cost,
                        distance,
                        departure.edge,
                        &self.parent,
                    );
                }
            }
        }
    }

    // Seeds the arrival states that may turn onto `context`, or every state when unconstrained.
    fn seed_target(&self, end: u32, context: usize, data: &mut SearchData) {
        for &state in &self.states[end as usize] {
            if context == usize::MAX
                || self
                    .turns
                    .permits(end, self.arrival_edges[state as usize], context)
            {
                data.seed(state, 0.0, 0.0, usize::MAX, &self.parent);
            }
        }
    }

    fn sweep_up(&self, metric: &Metric, data: &mut SearchData, reverse: bool) {
        // Each higher filled neighbor is an ancestor: the higher neighbors form a clique,
        // so induction along the smallest higher neighbor proves ancestor containment.
        // Rank order is a topological order. No settled state can receive a later update.
        data.order.sort_unstable();
        for &low in &data.order {
            let label = data.records[low as usize];
            if label.cost >= f32::MAX {
                continue;
            }
            for &(high, arc) in &self.up[low as usize] {
                let directed = arc * 2 + usize::from(reverse);
                let cost = label.cost + metric.costs[directed];
                let target = &mut data.records[high as usize];
                debug_assert_eq!(target.epoch, data.epoch);
                if cost < target.cost {
                    *target = Label {
                        epoch: data.epoch,
                        cost,
                        distance: label.distance + metric.distances[directed],
                        arc: directed,
                        previous: low,
                        seed_edge: usize::MAX,
                    };
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn search(
        &self,
        start: u32,
        end: u32,
        incoming: usize,
        outgoing: usize,
        graph: &RegionGraph,
        mask: u8,
        route: RouteMetric,
        scratch: &mut CchQueryScratch,
        first_hop: Option<&dyn Fn(usize) -> bool>,
    ) -> Option<(f32, u32)> {
        crate::debug::work::add(crate::debug::work::Work::CchPointSearches, 1);
        if self.parent.is_empty() {
            return None;
        }
        scratch.prepare(self, graph);
        let Selected {
            metric,
            key,
            weights,
        } = self.selected(mask, route);
        // A first-hop restriction is never retained: its forward sweep is not the origin's.
        let fwd_key = first_hop.is_none().then_some((
            key,
            mask,
            start,
            self.source_context(start, incoming, mask),
        ));
        let target = self.target_context(end, outgoing, mask);
        let bwd_key = Some((key, mask, end, target));
        let forward = &mut scratch.fwd_data;
        let backward = &mut scratch.bwd_data;
        if fwd_key.is_none() || scratch.fwd_key != fwd_key {
            forward.clear();
            self.seed_source(start, incoming, mask, forward, first_hop, weights);
            self.sweep_up(metric, forward, false);
            scratch.fwd_key = fwd_key;
        }
        if scratch.bwd_key != bwd_key {
            backward.clear();
            self.seed_target(end, target, backward);
            self.sweep_up(metric, backward, true);
            scratch.bwd_key = bwd_key;
        }
        let mut best = (f32::INFINITY, u32::MAX);
        for &state in &forward.order {
            let b = backward.records[state as usize];
            if b.epoch != backward.epoch {
                continue;
            }
            let cost = forward.records[state as usize].cost + b.cost;
            if cost < best.0 {
                best = (cost, state);
            }
        }
        (best.0 < f32::MAX).then_some(best)
    }

    /// Finds a deterministic shortest route, preserving the incoming-edge turn context at
    /// `start` and the turn onto `outgoing` (the edge left on after `end`, or `usize::MAX`).
    /// Cost uses f32 hierarchy sums; physical distance follows the selected path witnesses.
    pub fn find_path(
        &self,
        start: u32,
        end: u32,
        incoming: usize,
        outgoing: usize,
        graph: &RegionGraph,
        mask: u8,
    ) -> Option<(f32, f32, Vec<u32>)> {
        OWNED_PATH_SCRATCH.with_borrow_mut(|scratch| {
            self.find_path_in(
                start,
                end,
                incoming,
                outgoing,
                graph,
                mask,
                RouteMetric::FreeFlow,
                scratch,
                None,
            )
            .map(|(cost, distance, nodes)| (cost, distance, nodes.to_vec()))
        })
    }

    /// Canonical incoming-edge context for retaining an exact query's costs and witness.
    /// Pedestrian queries ignore vehicle turns; unrestricted origins ignore incoming edges.
    /// Restricted vehicle origins retain the original edge, including nonincident sentinels.
    pub(crate) fn source_context(&self, start: u32, incoming: usize, mask: u8) -> usize {
        if mask == TransitFlags::FOOT
            || !self
                .turns
                .restricted
                .get(start as usize)
                .copied()
                .unwrap_or(false)
        {
            usize::MAX
        } else {
            incoming
        }
    }

    /// Canonical exit context for retaining an exact query's backward labels: `outgoing` when
    /// some vehicle arrival state at `end` may not turn onto it (a U-turn away from a dead
    /// end, or a whitelist), otherwise `usize::MAX`. Pedestrian queries ignore vehicle turns.
    /// O(arrival states at `end`) with O(log T) whitelist lookups; allocation-free.
    pub(crate) fn target_context(&self, end: u32, outgoing: usize, mask: u8) -> usize {
        let constrained = mask != TransitFlags::FOOT
            && outgoing != usize::MAX
            && self
                .turns
                .restricted
                .get(end as usize)
                .copied()
                .unwrap_or(false)
            && self.states[end as usize].iter().any(|&state| {
                !self
                    .turns
                    .permits(end, self.arrival_edges[state as usize], outgoing)
            });
        if constrained { outgoing } else { usize::MAX }
    }

    // A route from a node to itself is empty unless its two ends need a forbidden turn there;
    // the search then finds the shortest legal loop.
    pub(super) fn turns_in_place(
        &self,
        node: u32,
        incoming: usize,
        outgoing: usize,
        mask: u8,
    ) -> bool {
        mask == TransitFlags::FOOT || self.vehicle_turn_permitted(node, incoming, outgoing)
    }

    /// Whether a vehicle may turn from `incoming` onto `outgoing` at `node`, exactly as routes
    /// do; `usize::MAX` on either side is unconstrained. O(1), or O(log T) at a whitelist.
    pub(crate) fn vehicle_turn_permitted(
        &self,
        node: u32,
        incoming: usize,
        outgoing: usize,
    ) -> bool {
        incoming == usize::MAX
            || outgoing == usize::MAX
            || node as usize >= self.turns.restricted.len()
            || self.turns.permits(node, incoming, outgoing)
    }

    /// Quotes a route in O(H log H + A_H), for H ancestors and their A_H upward arcs.
    /// The source and target may each seed multiple arrival states; storage is reused.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn find_cost(
        &self,
        start: u32,
        end: u32,
        incoming: usize,
        outgoing: usize,
        graph: &RegionGraph,
        mask: u8,
        scratch: &mut CchQueryScratch,
    ) -> Option<f32> {
        if start as usize >= self.states.len() || end as usize >= self.states.len() {
            return None;
        }
        if start == end && self.turns_in_place(start, incoming, outgoing, mask) {
            return Some(0.0);
        }
        self.search(
            start,
            end,
            incoming,
            outgoing,
            graph,
            mask,
            RouteMetric::FreeFlow,
            scratch,
            None,
        )
        .map(|(cost, _)| cost)
    }

    /// Materializes the same selected route into prepared caller-owned storage. With
    /// `first_hop`, the route may leave `start` only on an edge it accepts (a car's lane reaches
    /// only some of the node's exits: the lane-aware replan after a missed turn); the origin is
    /// then seeded per accepted departure and that forward sweep is never retained, so a later
    /// unrestricted query from the same origin is unchanged. One predicate call per departure.
    /// `route` picks the metric: [`RouteMetric::Congested`] reads the adopted car-congestion
    /// metric for a car mask (`TRAFFIC-17`), free flow otherwise.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn find_path_in<'s>(
        &self,
        start: u32,
        end: u32,
        incoming: usize,
        outgoing: usize,
        graph: &RegionGraph,
        mask: u8,
        route: RouteMetric,
        scratch: &'s mut CchPathScratch,
        first_hop: Option<&dyn Fn(usize) -> bool>,
    ) -> Option<(f32, f32, &'s [u32])> {
        if start as usize >= self.states.len() || end as usize >= self.states.len() {
            return None;
        }
        scratch.edges.clear();
        scratch.shortcuts.clear();
        scratch.nodes.clear();
        if start == end && self.turns_in_place(start, incoming, outgoing, mask) {
            scratch.nodes.push(start);
            return Some((0.0, 0.0, &scratch.nodes));
        }
        scratch.prepare(self, graph);
        let (cost, meeting) = self.search(
            start,
            end,
            incoming,
            outgoing,
            graph,
            mask,
            route,
            &mut scratch.query,
            first_hop,
        )?;
        let metric = self.selected(mask, route).metric;
        let forward = &scratch.query.fwd_data.records;
        let backward = &scratch.query.bwd_data.records;
        let distance = forward[meeting as usize].distance + backward[meeting as usize].distance;
        let mut state = meeting;
        while forward[state as usize].arc != usize::MAX {
            scratch.shortcuts.push(forward[state as usize].arc);
            state = forward[state as usize].previous;
        }
        if forward[state as usize].seed_edge != usize::MAX {
            scratch.edges.push(forward[state as usize].seed_edge);
        }
        Self::unpack(metric, &mut scratch.shortcuts, &mut scratch.edges);
        state = meeting;
        while backward[state as usize].arc != usize::MAX {
            scratch.shortcuts.push(backward[state as usize].arc);
            state = backward[state as usize].previous;
        }
        scratch.shortcuts.reverse();
        Self::unpack(metric, &mut scratch.shortcuts, &mut scratch.edges);
        let mut node = start;
        scratch.nodes.push(node);
        for &edge in &scratch.edges {
            let edge = graph.edge(edge);
            node = if edge.start_node == node {
                edge.end_node
            } else {
                edge.start_node
            };
            scratch.nodes.push(node);
        }
        // The walk ends at `end` whenever the hierarchy is the walked graph's; callers route only
        // on a current hierarchy (`TransitNetwork::cch_current`, `TRAFFIC-47`). A caller that
        // breaks that gets no path in a release build, never another walk: one comparison after
        // the O(path edges) walk, no allocation.
        debug_assert_eq!(node, end);
        if node != end {
            scratch.nodes.clear();
            return None;
        }
        Some((cost, distance, &scratch.nodes))
    }

    /// Implements the full descending PHAST sweep over the same customized turn states.
    pub(super) fn all_costs(&self, start: u32, _graph: &RegionGraph, mask: u8) -> Vec<f32> {
        let mut nodes = vec![f32::INFINITY; self.states.len()];
        if start as usize >= nodes.len() {
            return nodes;
        }
        nodes[start as usize] = 0.0;
        if self.parent.is_empty() {
            return nodes;
        }
        let mut data = SearchData::default();
        data.prepare(self.parent.len());
        data.clear();
        self.seed_source(start, usize::MAX, mask, &mut data, None, None);
        let metric = &self.profiles[self.profile_for_mask[mask as usize] as usize];
        self.sweep_up(metric, &mut data, false);
        let mut costs = vec![f32::INFINITY; self.parent.len()];
        for &state in &data.order {
            costs[state as usize] = data.records[state as usize].cost;
        }
        for low in (0..costs.len()).rev() {
            for &(high, arc) in &self.up[low] {
                costs[low] = costs[low].min(costs[high as usize] + metric.costs[arc * 2 + 1]);
            }
        }
        for (node, states) in self.states.iter().enumerate() {
            for &state in states {
                nodes[node] = nodes[node].min(costs[state as usize]);
            }
        }
        nodes
    }

    fn unpack(metric: &Metric, stack: &mut Vec<usize>, edges: &mut Vec<usize>) {
        while let Some(arc) = stack.pop() {
            let witness = metric.witnesses[arc];
            if witness.edge != usize::MAX {
                edges.push(witness.edge);
            } else {
                stack.push(witness.right);
                stack.push(witness.left);
            }
        }
    }
}

#[cfg(test)]
impl CchQueryScratch {
    /// Reports every allocated search buffer for the no-growth regression.
    pub(super) fn capacities(&self) -> [usize; 4] {
        [
            self.fwd_data.order.capacity(),
            self.bwd_data.order.capacity(),
            self.fwd_data.records.capacity(),
            self.bwd_data.records.capacity(),
        ]
    }
    /// Forces the next query through epoch rollover.
    pub(super) fn roll_epochs_over(&mut self) {
        self.fwd_key = None;
        self.bwd_key = None;
        self.fwd_data.epoch = u64::MAX;
        self.bwd_data.epoch = u64::MAX;
    }
}
#[cfg(test)]
impl CchPathScratch {
    /// Exposes the actual concrete witness to the independent route validation test.
    pub(super) fn selected_edges(&self) -> &[usize] {
        &self.edges
    }
    /// Reports each path buffer for the no-growth regression.
    pub(super) fn capacities(&self) -> [usize; 3] {
        [
            self.edges.capacity(),
            self.shortcuts.capacity(),
            self.nodes.capacity(),
        ]
    }
}

#[cfg(test)]
mod endpoint_tests {
    use super::*;
    use crate::simulation::network::{graph::Edge, types::NodeType};
    use godot::prelude::Vector3;

    fn grid() -> RegionGraph {
        let mut graph = RegionGraph::new();
        for node in 0..289 {
            graph.add_node(
                Vector3::new((node % 17) as f32, 0.0, (node / 17) as f32),
                NodeType::Junction,
            );
        }
        for node in 0..289 {
            for target in [
                ((node % 17) < 16).then_some(node + 1),
                (node < 272).then_some(node + 17),
            ]
            .into_iter()
            .flatten()
            {
                graph.add_edge(Edge {
                    start_node: node,
                    end_node: target,
                    base_cost: 1.0 + (node % 7) as f32 / 13.0,
                    physical_length: 1.0,
                    allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
                    sidewalks: crate::simulation::network::graph::SidewalkSides::BOTH,
                    fwd_lanes: 1,
                    bkw_lanes: 1,
                    ..Default::default()
                });
            }
        }
        graph.rebuild_adjacency_list();
        graph
    }

    #[test]
    fn endpoint_sweeps_retain_only_matching_inputs_and_survive_clone_and_rollover() {
        let mut graph = grid();
        let mut cch = CchGraph::build(&graph);
        let mut scratch = CchPathScratch::default();
        scratch.prepare(&cch, &graph);
        let capacity = scratch.query.capacities();
        for phase in 0..4 {
            match phase {
                1 => {
                    graph.edge_mut(0).base_cost *= 3.0;
                    cch.customize(&graph);
                }
                2 => {
                    scratch.query = scratch.query.clone();
                }
                3 => {
                    scratch.query.roll_epochs_over();
                }
                _ => {}
            }
            for (start, end, mode, retained) in [
                (0, 288, TransitFlags::CAR, [false, false]),
                (0, 287, TransitFlags::CAR, [true, false]),
                (1, 287, TransitFlags::CAR, [false, true]),
                (1, 287, TransitFlags::CAR, [true, true]),
                (1, 287, TransitFlags::FOOT, [false, false]),
                (0, 288, TransitFlags::CAR, [false, false]),
            ] {
                let before = [scratch.query.fwd_data.epoch, scratch.query.bwd_data.epoch];
                let actual = cch
                    .find_path_in(
                        start,
                        end,
                        usize::MAX,
                        usize::MAX,
                        &graph,
                        mode,
                        RouteMetric::FreeFlow,
                        &mut scratch,
                        None,
                    )
                    .map(|(cost, distance, nodes)| {
                        (cost.to_bits(), distance.to_bits(), nodes.to_vec())
                    });
                let mut fresh = CchPathScratch::default();
                let expected = cch
                    .find_path_in(
                        start,
                        end,
                        usize::MAX,
                        usize::MAX,
                        &graph,
                        mode,
                        RouteMetric::FreeFlow,
                        &mut fresh,
                        None,
                    )
                    .map(|(cost, distance, nodes)| {
                        (cost.to_bits(), distance.to_bits(), nodes.to_vec())
                    });
                assert_eq!(actual, expected);
                assert_eq!(scratch.selected_edges(), fresh.selected_edges());
                let after = [scratch.query.fwd_data.epoch, scratch.query.bwd_data.epoch];
                assert_eq!(
                    std::array::from_fn::<_, 2, _>(|side| before[side] == after[side]),
                    retained
                );
                assert_eq!(scratch.query.capacities(), capacity);
            }
        }
        let rebuilt = CchGraph::build(&graph);
        scratch.query.prepare(&rebuilt, &graph);
        assert!(scratch.query.fwd_key.is_none() && scratch.query.bwd_key.is_none());
    }

    // `TRAFFIC-47`: a query never hands back a walk that ends off its end node. A commit's split
    // keeps the first half's edge id, ending at the new node, and appends the second half; the
    // hierarchy built before it routes node 0 to node 2 over roads 0 and 1, which in the split
    // graph walk to the new node. Callers route only on a current hierarchy, so this is a
    // caller's bug: a debug build stops at the walk's assertion, a release build returns no path.
    // On the rebuilt hierarchy the walk crosses the new node and ends at node 2.
    #[test]
    fn a_hierarchy_of_another_graph_returns_no_walk_off_its_end() {
        let mut graph = RegionGraph::new();
        for x in [0.0, 100.0, 200.0] {
            graph.add_node(Vector3::new(x, 0.0, 0.0), NodeType::Junction);
        }
        for (start, end) in [(0, 1), (1, 2)] {
            let geometry = vec![graph.node(start).pos, graph.node(end).pos];
            graph.add_edge(Edge {
                start_node: start,
                end_node: end,
                base_cost: 10.0,
                physical_length: 100.0,
                allowed_types: TransitFlags::CAR,
                fwd_lanes: 1,
                bkw_lanes: 1,
                geometry: geometry.clone(),
                physical_geometry: geometry,
                ..Default::default()
            });
        }
        graph.rebuild_adjacency_list();
        let stale = CchGraph::build(&graph);
        let middle = graph.add_node(Vector3::new(150.0, 0.0, 0.0), NodeType::Junction);
        crate::simulation::network::topology::split_edge_graph(&mut graph, 1, 0, middle, None)
            .expect("the split");
        assert_eq!((graph.edge(1).end_node, graph.edge_count()), (middle, 3));
        let walk = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut scratch = CchPathScratch::default();
            stale
                .find_path_in(
                    0,
                    2,
                    usize::MAX,
                    usize::MAX,
                    &graph,
                    TransitFlags::CAR,
                    RouteMetric::FreeFlow,
                    &mut scratch,
                    None,
                )
                .map(|(_, _, nodes)| nodes.to_vec())
        }));
        match walk {
            Err(panic) => assert!(
                cfg!(debug_assertions)
                    && panic
                        .downcast_ref::<String>()
                        .is_some_and(|message| message.contains("left == right")),
                "only the walk's debug assertion stops the query"
            ),
            Ok(walk) => assert_eq!(walk, None, "no walk off its end"),
        }
        let current = CchGraph::build(&graph);
        assert_eq!(
            current
                .find_path(0, 2, usize::MAX, usize::MAX, &graph, TransitFlags::CAR)
                .map(|(_, _, nodes)| nodes),
            Some(vec![0, 1, middle, 2])
        );
    }

    #[test]
    #[ignore = "manual paired release timing of exact endpoint sweep retention"]
    fn benchmark_cch_endpoint_sweeps() {
        use std::{hint::black_box, time::Instant};
        let graph = grid();
        let cch = CchGraph::build(&graph);
        let mut scratch = CchQueryScratch::default();
        scratch.prepare(&cch, &graph);
        for group in [1, 2, 16] {
            let queries: Vec<_> = (0..4_096)
                .map(|index| {
                    (
                        ((index / group * 13) % 289) as u32,
                        ((index * 37 + 1) % 289) as u32,
                    )
                })
                .collect();
            let expected: Vec<_> = queries
                .iter()
                .map(|&(start, end)| {
                    scratch.fwd_key = None;
                    scratch.bwd_key = None;
                    cch.find_cost(
                        start,
                        end,
                        usize::MAX,
                        usize::MAX,
                        &graph,
                        TransitFlags::CAR,
                        &mut scratch,
                    )
                    .map(f32::to_bits)
                })
                .collect();
            for pair in 0..11 {
                for retained in if pair % 2 == 0 {
                    [false, true]
                } else {
                    [true, false]
                } {
                    let begin = Instant::now();
                    for (&(start, end), &expected) in queries.iter().zip(&expected) {
                        if !retained {
                            scratch.fwd_key = None;
                            scratch.bwd_key = None;
                        }
                        let actual = cch.find_cost(
                            start,
                            end,
                            usize::MAX,
                            usize::MAX,
                            &graph,
                            TransitFlags::CAR,
                            &mut scratch,
                        );
                        assert_eq!(black_box(actual.map(f32::to_bits)), expected);
                    }
                    eprintln!(
                        "CCH_ENDPOINT {}",
                        serde_json::json!({ "group": group,
                        "pair": pair, "retained": retained,
                        "query_ns": begin.elapsed().as_secs_f64() * 1e9 / queries.len() as f64 })
                    );
                }
            }
        }
    }
}
