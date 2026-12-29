// SPDX-License-Identifier: GPL-3.0-or-later

//! Heap-free topological queries over unions of elimination-tree ancestor chains.

use super::*;

pub(super) mod buckets;
#[cfg(any(test, feature = "test-support"))]
pub(super) mod restricted;

#[derive(Clone, Copy, Debug)]
struct Label {
    epoch: u64,
    cost: f32,
    metres: RouteMetres,
    arc: usize,
    previous: u32,
    seed_edge: usize,
}
impl Default for Label {
    fn default() -> Self {
        Self {
            epoch: 0,
            cost: f32::INFINITY,
            metres: RouteMetres::default(),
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
    fn seed(&mut self, node: u32, cost: f32, metres: RouteMetres, edge: usize, parents: &[u32]) {
        self.ancestors(node, parents);
        if cost < self.records[node as usize].cost {
            self.records[node as usize] = Label {
                epoch: self.epoch,
                cost,
                metres,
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
}

// Sweeps kept per side, the live one included. A store scan alternates walk and drive legs over
// the claimer's and the store's places, so four origins and two targets catch its repeats.
const KEPT_FORWARD: usize = 4;
const KEPT_BACKWARD: usize = 2;

// The metric's (congested, revision) key, the mode, the endpoint and its turn context.
type SweepKey = ((bool, u64), u8, u32, usize);

// One finished sweep without its dense array: the sorted ancestor list and those states' labels.
#[derive(Debug, Default)]
struct KeptSweep {
    key: Option<SweepKey>,
    order: Vec<u32>,
    labels: Vec<Label>,
}
impl KeptSweep {
    fn prepare(&mut self, chain: usize) {
        self.key = None;
        self.order.clear();
        self.order.reserve_exact(chain);
        self.labels.clear();
        self.labels.reserve_exact(chain);
    }
    fn store(&mut self, key: SweepKey, data: &SearchData) {
        debug_assert!(data.order.len() <= self.order.capacity().min(self.labels.capacity()));
        self.order.clear();
        self.order.extend_from_slice(&data.order);
        self.labels.clear();
        self.labels
            .extend(data.order.iter().map(|&state| data.records[state as usize]));
        self.key = Some(key);
    }
    // Writes the labels back under `data`'s next epoch; the order is already in rank order.
    fn restore(&self, data: &mut SearchData) {
        data.clear();
        data.order.extend_from_slice(&self.order);
        for (&state, label) in self.order.iter().zip(&self.labels) {
            data.records[state as usize] = Label {
                epoch: data.epoch,
                ..*label
            };
        }
    }
}

// One direction's dense labels and its last `N` sweeps, most recently used first. A sweep depends
// on one endpoint only, so its exact labels and witnesses answer every query with the same key.
#[derive(Debug)]
struct SweepSide<const N: usize> {
    data: SearchData,
    // Whether `data` holds the sweep of `kept[0]`.
    live: bool,
    kept: [KeptSweep; N],
    #[cfg(any(test, feature = "test-support"))]
    sweeps: usize,
}
impl<const N: usize> Default for SweepSide<N> {
    fn default() -> Self {
        Self {
            data: SearchData::default(),
            live: false,
            kept: std::array::from_fn(|_| KeptSweep::default()),
            #[cfg(any(test, feature = "test-support"))]
            sweeps: 0,
        }
    }
}
impl<const N: usize> SweepSide<N> {
    // Drops every kept sweep and reserves `states` dense labels and `chain` labels per slot.
    fn prepare(&mut self, states: usize, chain: usize) {
        self.data.prepare(states);
        self.live = false;
        for kept in &mut self.kept {
            kept.prepare(chain);
        }
    }
    // Leaves the sweep of `key` in `data`: at most N key compares, then nothing when it is live,
    // O(chain) label writes when it is kept, else `sweep` and an O(chain) copy over the least
    // recently used slot. A sweep without a key runs every time and is never kept.
    fn load(&mut self, key: Option<SweepKey>, sweep: impl FnOnce(&mut SearchData)) {
        let hit = key.and_then(|_| self.kept.iter().position(|kept| kept.key == key));
        if self.live && hit == Some(0) {
            return;
        }
        self.live = false;
        if let Some(hit) = hit {
            self.kept[..=hit].rotate_right(1);
            self.kept[0].restore(&mut self.data);
            self.live = true;
            return;
        }
        self.data.clear();
        sweep(&mut self.data);
        #[cfg(any(test, feature = "test-support"))]
        {
            self.sweeps += 1;
        }
        if let Some(key) = key {
            self.kept.rotate_right(1);
            self.kept[0].store(key, &self.data);
            self.live = true;
        }
    }
}

/// Reusable dense labels and ancestor lists, and the last few sweeps of each side as compact
/// copies; prepared queries allocate no search storage.
#[derive(Debug, Default)]
pub struct CchQueryScratch {
    revision: Option<(u32, usize)>,
    // Labels reserved per kept sweep: the hierarchy's `retained_chain`.
    chain: usize,
    fwd: SweepSide<KEPT_FORWARD>,
    bwd: SweepSide<KEPT_BACKWARD>,
}
impl Clone for CchQueryScratch {
    // The same storage without the sweeps.
    fn clone(&self) -> Self {
        let mut result = Self {
            revision: self.revision,
            chain: self.chain,
            ..Self::default()
        };
        result.reserve(self.fwd.data.records.len());
        result
    }
}
impl CchQueryScratch {
    /// Allocates worker storage only when the hierarchy changes: O(arrival states) dense labels
    /// and six kept sweeps of the hierarchy's longest endpoint chain
    /// (`CchGraph::retained_chain`, computed once by its build).
    pub fn prepare(&mut self, cch: &CchGraph, _graph: &RegionGraph) {
        let revision = (cch.build_generation, cch.parent.len());
        if self.revision == Some(revision) {
            return;
        }
        self.chain = cch.retained_chain;
        self.reserve(cch.parent.len());
        self.revision = Some(revision);
    }
    fn reserve(&mut self, states: usize) {
        self.fwd.prepare(states, self.chain);
        self.bwd.prepare(states, self.chain);
    }
    // The last search's metres through `meeting`.
    fn metres_at(&self, meeting: u32) -> RouteMetres {
        self.fwd.data.records[meeting as usize].metres
            + self.bwd.data.records[meeting as usize].metres
    }
}

/// Query and reconstruction buffers for borrowed path results.
#[derive(Debug, Default)]
pub struct CchPathScratch {
    query: CchQueryScratch,
    edges: Vec<usize>,
    shortcuts: Vec<usize>,
    nodes: Vec<u32>,
    metres: RouteMetres,
}
impl CchPathScratch {
    /// The metres of the last reconstructed path.
    pub fn metres(&self) -> RouteMetres {
        self.metres
    }
    /// Borrows the last reconstructed road-node path.
    pub fn nodes(&self) -> &[u32] {
        &self.nodes
    }
    /// Reuses the search buffers without changing the last reconstructed path.
    pub fn query(&mut self) -> &mut CchQueryScratch {
        &mut self.query
    }
    /// Reserves O(states + road edges) search and unpacking storage per topology.
    pub fn prepare(&mut self, cch: &CchGraph, graph: &RegionGraph) {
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
    // The most states a kept sweep can hold. A sweep visits exactly the union of its seeds'
    // ancestor chains, and an endpoint without a first-hop restriction seeds only
    // - backward: some of the node's own states;
    // - forward: the node's single state, or at a restricted node some of its departures' targets.
    // So the largest union over each node's states and over each restricted node's departure
    // targets bounds every one. Ranks rise along a chain, so the lowest state of a union is
    // counted once and replaced by its parent until the chains meet; the rest is one depth.
    // O(states + sum of chain lengths below the meeting), once per hierarchy, in its build.
    pub(super) fn retained_chain_bound(&self) -> usize {
        let mut depth = vec![0_usize; self.parent.len()];
        for state in (0..depth.len()).rev() {
            let parent = self.parent[state];
            depth[state] = 1 + depth.get(parent as usize).copied().unwrap_or(0);
        }
        let mut heads = Vec::new();
        let mut bound = 0;
        for (node, states) in self.states.iter().enumerate() {
            bound = bound.max(self.chain_union(states.iter().copied(), &depth, &mut heads));
            if self.turns.restricted[node] {
                let targets = self.departures[node]
                    .iter()
                    .map(|departure| departure.target);
                bound = bound.max(self.chain_union(targets, &depth, &mut heads));
            }
        }
        bound
    }

    // States on the union of the seeds' ancestor chains, with `depth` states on each chain.
    fn chain_union(
        &self,
        seeds: impl Iterator<Item = u32>,
        depth: &[usize],
        heads: &mut Vec<u32>,
    ) -> usize {
        heads.clear();
        for seed in seeds {
            if !heads.contains(&seed) {
                heads.push(seed);
            }
        }
        let mut below = 0;
        while heads.len() > 1 {
            let lowest = (0..heads.len()).min_by_key(|&head| heads[head]).unwrap();
            let parent = self.parent[heads[lowest] as usize];
            below += 1;
            if parent == u32::MAX || heads.contains(&parent) {
                heads.swap_remove(lowest);
            } else {
                heads[lowest] = parent;
            }
        }
        below + heads.first().map_or(0, |&head| depth[head as usize])
    }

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
                RouteMetres::default(),
                usize::MAX,
                &self.parent,
            );
        } else {
            for departure in &self.departures[start as usize] {
                if departure.flags & mask != 0
                    && first_hop.is_none_or(|first_hop| first_hop(departure.edge))
                    && self.is_turn_allowed(start, incoming, departure.edge, mask)
                {
                    let (mut cost, mut metres) = self.base_metric[departure.edge];
                    if mask == TransitFlags::FOOT {
                        (cost, metres) = self.base_walk[departure.edge];
                    } else if let Some(weights) = weights {
                        cost = weights[2 * departure.edge + usize::from(!departure.forward)];
                    }
                    data.seed(
                        departure.target,
                        cost,
                        metres,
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
                data.seed(
                    state,
                    0.0,
                    RouteMetres::default(),
                    usize::MAX,
                    &self.parent,
                );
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
                        metres: label.metres + metric.metres[directed],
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
        scratch.fwd.load(fwd_key, |data| {
            self.seed_source(start, incoming, mask, data, first_hop, weights);
            self.sweep_up(metric, data, false);
        });
        scratch.bwd.load(bwd_key, |data| {
            self.seed_target(end, target, data);
            self.sweep_up(metric, data, true);
        });
        let (forward, backward) = (&scratch.fwd.data, &scratch.bwd.data);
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
    /// Cost uses f32 hierarchy sums; the distance (`RouteMetres::road_m`) follows the selected
    /// path witnesses.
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
    pub fn source_context(&self, start: u32, incoming: usize, mask: u8) -> usize {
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
    pub fn target_context(&self, end: u32, outgoing: usize, mask: u8) -> usize {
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
    pub fn vehicle_turn_permitted(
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
    pub fn find_cost(
        &self,
        start: u32,
        end: u32,
        incoming: usize,
        outgoing: usize,
        graph: &RegionGraph,
        mask: u8,
        scratch: &mut CchQueryScratch,
    ) -> Option<f32> {
        self.find_quote(start, end, incoming, outgoing, graph, mask, scratch)
            .map(|(cost, _)| cost)
    }

    /// [`Self::find_cost`] with the metres of the selected route, from the same one search.
    #[allow(clippy::too_many_arguments)]
    pub fn find_quote(
        &self,
        start: u32,
        end: u32,
        incoming: usize,
        outgoing: usize,
        graph: &RegionGraph,
        mask: u8,
        scratch: &mut CchQueryScratch,
    ) -> Option<(f32, RouteMetres)> {
        if start as usize >= self.states.len() || end as usize >= self.states.len() {
            return None;
        }
        if start == end && self.turns_in_place(start, incoming, outgoing, mask) {
            return Some((0.0, RouteMetres::default()));
        }
        let (cost, meeting) = self.search(
            start,
            end,
            incoming,
            outgoing,
            graph,
            mask,
            RouteMetric::FreeFlow,
            scratch,
            None,
        )?;
        Some((cost, scratch.metres_at(meeting)))
    }

    /// Materializes the same selected route into prepared caller-owned storage. With
    /// `first_hop`, the route may leave `start` only on an edge it accepts (a car's lane reaches
    /// only some of the node's exits: the lane-aware replan after a missed turn); the origin is
    /// then seeded per accepted departure and that forward sweep is never retained, so a later
    /// unrestricted query from the same origin is unchanged. One predicate call per departure.
    /// `route` picks the metric: [`RouteMetric::Congested`] reads the adopted car-congestion
    /// metric for a car mask (`TRAFFIC-17`), free flow otherwise.
    #[allow(clippy::too_many_arguments)]
    pub fn find_path_in<'s>(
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
            scratch.metres = RouteMetres::default();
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
        let forward = &scratch.query.fwd.data.records;
        let backward = &scratch.query.bwd.data.records;
        scratch.metres = scratch.query.metres_at(meeting);
        let distance = scratch.metres.road_m;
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

#[cfg(any(test, feature = "test-support"))]
impl CchQueryScratch {
    /// Reports the allocated search buffers for the no-growth regression: order lists, then
    /// labels, each side's dense and kept ones together (a use reorders the kept slots).
    #[cfg(test)]
    pub(super) fn capacities(&self) -> [usize; 4] {
        fn side<const N: usize>(side: &SweepSide<N>) -> [usize; 2] {
            side.kept.iter().fold(
                [side.data.order.capacity(), side.data.records.capacity()],
                |[order, labels], kept| {
                    [
                        order + kept.order.capacity(),
                        labels + kept.labels.capacity(),
                    ]
                },
            )
        }
        let (fwd, bwd) = (side(&self.fwd), side(&self.bwd));
        [fwd[0], bwd[0], fwd[1], bwd[1]]
    }
    /// Forces the next sweep or restored sweep of each side through epoch rollover.
    #[cfg(test)]
    pub(super) fn roll_epochs_over(&mut self) {
        self.fwd.live = false;
        self.bwd.live = false;
        self.fwd.data.epoch = u64::MAX;
        self.bwd.data.epoch = u64::MAX;
    }
    // Drops the kept sweeps: the control of the retention benchmark.
    #[cfg(test)]
    fn forget(&mut self) {
        self.fwd.live = false;
        self.bwd.live = false;
        for kept in self.fwd.kept.iter_mut().chain(&mut self.bwd.kept) {
            kept.key = None;
        }
    }
    // Sweeps run so far, forward and backward.
    #[cfg(test)]
    fn sweeps(&self) -> [usize; 2] {
        [self.fwd.sweeps, self.bwd.sweeps]
    }
}
#[cfg(any(test, feature = "test-support"))]
impl CchPathScratch {
    /// Exposes the actual concrete witness to the independent route validation test.
    #[cfg(test)]
    pub(super) fn selected_edges(&self) -> &[usize] {
        &self.edges
    }
    /// Reports each path buffer for the no-growth regression.
    #[cfg(test)]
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
            // The kept sweeps survive only the epoch rollover: four origins, two targets.
            let kept = phase == 3;
            for (start, end, mode, retained) in [
                (0, 288, TransitFlags::CAR, [kept, kept]),
                (0, 287, TransitFlags::CAR, [true, false]),
                (1, 287, TransitFlags::CAR, [kept, true]),
                (1, 287, TransitFlags::CAR, [true, true]),
                (1, 287, TransitFlags::FOOT, [kept, false]),
                (0, 288, TransitFlags::CAR, [true, false]),
            ] {
                let before = scratch.query.sweeps();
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
                let after = scratch.query.sweeps();
                assert_eq!(
                    std::array::from_fn::<_, 2, _>(|side| before[side] == after[side]),
                    retained
                );
                assert_eq!(scratch.query.capacities(), capacity);
            }
        }
        let rebuilt = CchGraph::build(&graph);
        scratch.query.prepare(&rebuilt, &graph);
        assert!(!scratch.query.fwd.live && !scratch.query.bwd.live);
        assert!(scratch.query.fwd.kept.iter().all(|kept| kept.key.is_none()));
        assert!(scratch.query.bwd.kept.iter().all(|kept| kept.key.is_none()));
    }

    // One-ways and whitelists on the grid, so origins and targets have several turn contexts.
    fn restricted_grid() -> RegionGraph {
        let mut graph = grid();
        for (index, edge) in graph.edges_iter_mut().enumerate() {
            if index % 11 == 3 {
                edge.bkw_lanes = 0;
            }
        }
        for node in (20..260).step_by(3) {
            let arms = graph.node_adjacency(node).to_vec();
            for &outgoing in &arms[1..] {
                graph.add_lane_connection(node, arms[0], 0, outgoing, 0);
            }
            graph.add_lane_connection(node, arms[1], 0, arms[0], 0);
        }
        graph
    }

    fn congest(cch: &mut CchGraph, graph: &RegionGraph, step: usize) {
        let weights = graph
            .edges()
            .iter()
            .enumerate()
            .flat_map(|(id, edge)| {
                [
                    edge.base_cost + ((id + step) % 7) as f32,
                    edge.base_cost + ((id * 3 + step) % 5) as f32,
                ]
            })
            .collect();
        let metric = cch
            .congestion_customizer()
            .unwrap()
            .customize(weights, None);
        cch.adopt_congestion(metric);
    }

    // Every query of a random sequence gives a fresh scratch's cost, distance and path bit for
    // bit, and sweeps exactly when its key is not among the last four origins or two targets.
    #[test]
    fn kept_sweeps_answer_a_random_query_sequence_like_a_fresh_scratch() {
        fn keep<const N: usize>(recent: &mut Vec<SweepKey>, key: SweepKey) -> usize {
            let hit = recent.iter().position(|&kept| kept == key);
            if let Some(hit) = hit {
                recent.remove(hit);
            }
            recent.insert(0, key);
            recent.truncate(N);
            usize::from(hit.is_none())
        }
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = |bound: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % bound as u64) as usize
        };
        let mut graph = restricted_grid();
        let mut cch = CchGraph::build(&graph);
        congest(&mut cch, &graph, 0);
        let mut scratch = CchPathScratch::default();
        scratch.prepare(&cch, &graph);
        let mut capacity = scratch.query.capacities();
        let (mut origins, mut targets) = (Vec::new(), Vec::new());
        let (mut hits, mut restricted_hops, mut routes) = ([0; 2], 0, 0);
        for step in 0..3_000 {
            match step {
                600 | 2_100 => scratch.query.roll_epochs_over(),
                900 => {
                    scratch.query = scratch.query.clone();
                    origins.clear();
                    targets.clear();
                }
                1_200 => {
                    graph.edge_mut(40).base_cost *= 3.0;
                    cch.customize(&graph);
                }
                1_500 => congest(&mut cch, &graph, step),
                1_800 => {
                    let arms = graph.node_adjacency(24).to_vec();
                    graph.add_lane_connection(24, arms[0], 0, arms[1], 0);
                    cch = CchGraph::build(&graph);
                    congest(&mut cch, &graph, step);
                    scratch.prepare(&cch, &graph);
                    capacity = scratch.query.capacities();
                    origins.clear();
                    targets.clear();
                }
                _ => {}
            }
            let start = [20, 23, 24, 140][next(4)];
            let end = [265, 200, 24][next(3)];
            let arm = |node: u32, pick: usize| {
                let arms = graph.node_adjacency(node);
                arms.get(pick).copied().unwrap_or(usize::MAX)
            };
            let incoming = arm(start, [0, 1, 9][next(3)]);
            let outgoing = arm(end, [0, 9][next(2)]);
            let mode = [TransitFlags::CAR, TransitFlags::FOOT][next(2)];
            let route = [RouteMetric::FreeFlow, RouteMetric::Congested][next(2)];
            let barred = arm(start, 1);
            let hop = |edge: usize| edge != barred;
            let first_hop = (next(9) == 0).then_some(&hop as &dyn Fn(usize) -> bool);
            let before = scratch.query.sweeps();
            let run = |scratch: &mut CchPathScratch| {
                cch.find_path_in(
                    start, end, incoming, outgoing, &graph, mode, route, scratch, first_hop,
                )
                .map(|(cost, distance, nodes)| (cost.to_bits(), distance.to_bits(), nodes.to_vec()))
            };
            let mut fresh = CchPathScratch::default();
            let actual = run(&mut scratch);
            assert_eq!(actual, run(&mut fresh), "step={step} {start}->{end}");
            assert_eq!(scratch.selected_edges(), fresh.selected_edges());
            assert_eq!(scratch.query.capacities(), capacity);
            routes += usize::from(actual.is_some_and(|(_, _, nodes)| nodes.len() > 1));
            let after = scratch.query.sweeps();
            let swept: [usize; 2] = std::array::from_fn(|side| after[side] - before[side]);
            if start == end && cch.turns_in_place(start, incoming, outgoing, mode) {
                assert_eq!(swept, [0, 0]);
                continue;
            }
            let key = cch.selected(mode, route).key;
            let source = cch.source_context(start, incoming, mode);
            let target = cch.target_context(end, outgoing, mode);
            let origin = if first_hop.is_some() {
                // Swept every time, and the kept origins stay as they were.
                restricted_hops += 1;
                1
            } else {
                keep::<4>(&mut origins, (key, mode, start, source))
            };
            let expected = [origin, keep::<2>(&mut targets, (key, mode, end, target))];
            assert_eq!(swept, expected, "step={step}");
            hits[0] += 1 - swept[0];
            hits[1] += 1 - swept[1];
        }
        assert!(hits[0] > 300 && hits[1] > 300 && restricted_hops > 100 && routes > 2_000);
    }

    // The reserve of a kept sweep is the longest one any endpoint gives, no more and no less.
    #[test]
    fn the_retained_chain_bound_is_the_longest_endpoint_sweep() {
        for graph in [grid(), restricted_grid()] {
            let cch = CchGraph::build(&graph);
            let bound = cch.retained_chain;
            let mut data = SearchData::default();
            data.prepare(cch.parent.len());
            let mut longest = 0;
            for node in 0..graph.node_count() as u32 {
                data.clear();
                cch.seed_target(node, usize::MAX, &mut data);
                longest = longest.max(data.order.len());
                for &incoming in graph.node_adjacency(node).iter().chain([&usize::MAX]) {
                    data.clear();
                    cch.seed_source(node, incoming, u8::MAX, &mut data, None, None);
                    longest = longest.max(data.order.len());
                }
            }
            assert_eq!(bound, longest);
            assert!(
                bound < cch.parent.len() / 2,
                "{bound} of {}",
                cch.parent.len()
            );
        }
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
                    scratch.forget();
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
                            scratch.forget();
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
