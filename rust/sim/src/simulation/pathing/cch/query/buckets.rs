// SPDX-License-Identifier: GPL-3.0-or-later

//! Exact many-to-many costs with retained backward witnesses for pedestrian validation.
//!
//! One bucket of backward labels per target: the labels of that target's own upward search,
//! kept while the topology and the metric hold (`PERF-47`). A source's forward labels are joined
//! with the buckets of the targets asked for, so targets nobody asks for cost a source nothing
//! and a new target costs one search, whatever else the set holds.

use std::collections::HashMap;
use std::sync::OnceLock;

use super::*;

#[derive(Clone, Copy)]
struct TargetRecord {
    state: u32,
    cost: f32,
    metres: RouteMetres,
    // The directed arc towards the target, `u32::MAX` at a seed.
    arc: u32,
    previous: u32,
}
#[derive(Clone, Copy)]
struct Meeting {
    cost: f32,
    metres: RouteMetres,
    state: u32,
}

/// One target of a set and its bucket.
struct Target {
    // Road node and canonical exit context (see `CchGraph::target_context`).
    key: (u32, usize),
    // The latest use the set's owner stamped it with (`CchBuckets::retain_since`).
    stamp: u64,
    // The backward search's labels in ascending state order, once it ran.
    labels: OnceLock<Box<[TargetRecord]>>,
}

thread_local! {
    // Backward search scratch of this worker, sized by the largest hierarchy it searched.
    static BACKWARD: std::cell::RefCell<SearchData> = std::cell::RefCell::default();
}

/// Backward target searches shared by all sources under one topology and metric revision.
/// Buckets contain exactly the labels used by point queries, including their path witnesses, so
/// neither the order targets join in nor who searches one first can change an answer.
pub struct CchBuckets {
    /// Identifies this target numbering so worker caches cannot answer a different set. Targets
    /// that join keep it; dropping targets renews it.
    pub id: u64,
    revision: (u32, u64),
    mask: u8,
    // In joining order: a target keeps its index while the numbering holds.
    targets: Vec<Target>,
    index: HashMap<(u32, usize), u32, foldhash::fast::FixedState>,
    // Every target before this one has its bucket.
    next_unsearched: usize,
}

/// Reusable forward labels of a single source/context.
#[derive(Default)]
pub struct CchBucketSource {
    prepared: Option<(u64, u32, usize)>,
    forward: SearchData,
    start: u32,
    incoming: usize,
}
impl CchBucketSource {
    /// Reserves O(states) storage once per target numbering.
    pub fn prepare(&mut self, targets: &CchBuckets, cch: &CchGraph) {
        let revision = (targets.id, cch.build_generation, cch.parent.len());
        if self.prepared == Some(revision) {
            return;
        }
        self.forward.prepare(cch.parent.len());
        self.prepared = Some(revision);
    }
}

fn next_id() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT_ID: AtomicU64 = AtomicU64::new(0);
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

impl CchBuckets {
    /// An empty target set for `mask`'s metric at the hierarchy's current revision.
    pub fn new(cch: &CchGraph, mask: u8) -> Self {
        Self {
            id: next_id(),
            revision: (cch.build_generation, cch.metric_revision),
            mask,
            targets: Vec::new(),
            index: HashMap::default(),
            next_unsearched: 0,
        }
    }

    /// Adds the target at road node `node` left on `exit` (`usize::MAX` for none) if it is new,
    /// without searching it, and stamps it with `stamp`; the exit edge is dropped wherever
    /// every arrival may take it. O(1).
    pub fn insert(&mut self, cch: &CchGraph, node: u32, exit: usize, stamp: u64) {
        debug_assert!(self.is_current(cch));
        let key = (node, cch.target_context(node, exit, self.mask));
        let index = *self.index.entry(key).or_insert_with(|| {
            self.targets.push(Target {
                key,
                stamp,
                labels: OnceLock::new(),
            });
            (self.targets.len() - 1) as u32
        });
        let target = &mut self.targets[index as usize];
        target.stamp = target.stamp.max(stamp);
    }

    /// Runs the backward searches of at most `limit` targets that have none yet, in joining
    /// order, on Rayon with per-worker scratch; returns how many. O(searches), and O(1) with
    /// every target searched.
    pub fn search_next(&mut self, cch: &CchGraph, limit: usize) -> usize {
        let start = self.next_unsearched;
        let mut searches = 0;
        while searches < limit && self.next_unsearched < self.targets.len() {
            let target = &self.targets[self.next_unsearched];
            searches += usize::from(target.labels.get().is_none());
            self.next_unsearched += 1;
        }
        if searches > 0 {
            let (this, end) = (&*self, self.next_unsearched);
            crate::thread_pools::install(|| {
                (start..end)
                    .into_par_iter()
                    .with_min_len((end - start).div_ceil(rayon::current_num_threads()).max(1))
                    .for_each(|target| {
                        this.search_target(cch, target);
                    });
            });
        }
        searches
    }

    /// Makes sure target `target` has its bucket and returns whether this call searched it: a
    /// worker that finds another searching it waits for that one's labels. One upward search
    /// and one allocation of its labels the first time, O(1) afterwards.
    pub fn search_target(&self, cch: &CchGraph, target: usize) -> bool {
        let mut searched = false;
        let target = &self.targets[target];
        target.labels.get_or_init(|| {
            searched = true;
            crate::debug::work::add(crate::debug::work::Work::CchTargetSearches, 1);
            BACKWARD.with_borrow_mut(|scratch| cch.target_labels(target.key, self.mask, scratch))
        });
        searched
    }

    /// Targets that may still lack a bucket; those a source asked for first are counted until
    /// [`Self::search_next`] passes them. O(1).
    pub fn unsearched(&self) -> usize {
        self.targets.len() - self.next_unsearched
    }

    /// Drops the targets last stamped before `stamp`, once they are more than half of a set of
    /// at least [`Self::RETAINED_TARGETS`], so the kept rows are at most twice those in use. O(targets).
    pub fn retain_since(&mut self, stamp: u64) {
        if self.targets.len() < Self::RETAINED_TARGETS {
            return;
        }
        let live = self.targets.iter().filter(|t| t.stamp >= stamp).count();
        if 2 * live >= self.targets.len() {
            return;
        }
        self.targets.retain(|target| target.stamp >= stamp);
        self.index.clear();
        self.index
            .extend(self.targets.iter().enumerate().map(|(i, t)| (t.key, i as u32)));
        self.next_unsearched = 0;
        self.id = next_id();
    }

    /// Targets a set keeps without counting the ones to drop.
    const RETAINED_TARGETS: usize = 1_024;

    /// Builds the buckets of all `targets`, numbered in canonical order.
    #[cfg(any(test, feature = "test-support"))]
    pub fn build(cch: &CchGraph, targets: &[(u32, usize)], mask: u8) -> Self {
        let mut buckets = Self::new(cch, mask);
        let mut targets: Vec<_> = targets
            .iter()
            .map(|&(node, exit)| (node, cch.target_context(node, exit, mask)))
            .collect();
        targets.sort_unstable();
        for (node, exit) in targets {
            buckets.insert(cch, node, exit, 0);
        }
        buckets.search_next(cch, usize::MAX);
        buckets
    }

    /// Whether the topology and customized costs still match this prepared target set.
    pub fn is_current(&self, cch: &CchGraph) -> bool {
        self.revision == (cch.build_generation, cch.metric_revision)
    }

    /// Finds a target of the set in O(1) by road node and the edge left on after it.
    pub fn target_index(&self, cch: &CchGraph, node: u32, exit: usize) -> Option<usize> {
        self.index
            .get(&(node, cch.target_context(node, exit, self.mask)))
            .map(|&index| index as usize)
    }

    /// Number of targets, one more than the largest index.
    pub fn target_count(&self) -> usize {
        self.targets.len()
    }

    /// The targets' road nodes and canonical exits by index.
    #[cfg(any(test, feature = "test-support"))]
    pub fn targets(&self) -> impl Iterator<Item = (u32, usize)> {
        self.targets.iter().map(|target| target.key)
    }

    /// Runs one upward source search, whose labels [`Self::quote`] and [`Self::path_in`] join
    /// with the buckets of the targets asked for. O(H log H + A_H), whatever the number of
    /// targets; prepared calls allocate nothing.
    pub fn query_source(
        &self,
        cch: &CchGraph,
        start: u32,
        incoming: usize,
        source: &mut CchBucketSource,
    ) {
        crate::debug::work::add(crate::debug::work::Work::CchBucketSources, 1);
        source.prepare(self, cch);
        // No target lies at this start until the source is known to be valid.
        source.start = u32::MAX;
        source.incoming = incoming;
        source.forward.clear();
        if !self.is_current(cch) || start as usize >= cch.states.len() {
            return;
        }
        source.start = start;
        if !cch.parent.is_empty() {
            cch.seed_source(start, incoming, self.mask, &mut source.forward, None, None);
            cch.sweep_up(
                &cch.profiles[cch.profile_for_mask[self.mask as usize] as usize],
                &mut source.forward,
                false,
            );
        }
    }

    // Where the source's labels meet target `target`'s bucket most cheaply, as a point query
    // selects it; `None` if nowhere. O(labels of the bucket).
    fn meeting(
        &self,
        target: usize,
        cch: &CchGraph,
        source: &CchBucketSource,
    ) -> Option<Meeting> {
        if source.prepared.is_none_or(|(id, _, _)| id != self.id) || !self.is_current(cch) {
            return None;
        }
        let target = self.targets.get(target)?;
        // Same-node targets are empty routes unless their exit needs a forbidden turn; those
        // keep the shortest legal loop joined below, exactly as a point query does.
        let (node, exit) = target.key;
        if node == source.start && cch.turns_in_place(node, source.incoming, exit, self.mask) {
            return Some(Meeting {
                cost: 0.0,
                metres: RouteMetres::default(),
                state: u32::MAX,
            });
        }
        let labels = target
            .labels
            .get()
            .expect("a target is searched before its cost is read");
        // Ascending state order and strict improvements reproduce point-query meeting ties.
        let mut best = Meeting {
            cost: f32::INFINITY,
            metres: RouteMetres::default(),
            state: u32::MAX,
        };
        for label in labels {
            let forward = &source.forward.records[label.state as usize];
            let cost = forward.cost + label.cost;
            if forward.epoch == source.forward.epoch && cost < best.cost {
                best = Meeting {
                    cost,
                    metres: forward.metres + label.metres,
                    state: label.state,
                };
            }
        }
        (best.cost < f32::MAX).then_some(best)
    }

    /// [`Self::quote`]'s cost alone.
    #[cfg(any(test, feature = "test-support"))]
    pub fn cost(
        &self,
        target: usize,
        cch: &CchGraph,
        source: &CchBucketSource,
    ) -> Option<f32> {
        self.quote(target, cch, source).map(|(cost, _)| cost)
    }

    /// The exact point-query cost bits from the last queried source to a searched target, and the
    /// metres of that route. O(labels of its bucket).
    pub fn quote(
        &self,
        target: usize,
        cch: &CchGraph,
        source: &CchBucketSource,
    ) -> Option<(f32, RouteMetres)> {
        self.meeting(target, cch, source)
            .map(|meeting| (meeting.cost, meeting.metres))
    }

    /// Unpacks the identical point-query path for connector validation; no new search runs.
    pub fn path_in<'s>(
        &self,
        target: usize,
        cch: &CchGraph,
        graph: &RegionGraph,
        source: &CchBucketSource,
        scratch: &'s mut CchPathScratch,
    ) -> Option<(f32, &'s [u32])> {
        let Meeting {
            cost,
            metres,
            state: meeting,
        } = self.meeting(target, cch, source)?;
        scratch.metres = metres;
        scratch.edges.clear();
        scratch.shortcuts.clear();
        scratch.nodes.clear();
        if meeting == u32::MAX {
            scratch.nodes.push(source.start);
            return Some((cost, &scratch.nodes));
        }
        scratch.prepare(cch, graph);
        let metric = &cch.profiles[cch.profile_for_mask[self.mask as usize] as usize];
        let forward = &source.forward.records;
        let mut state = meeting;
        while forward[state as usize].arc != usize::MAX {
            scratch.shortcuts.push(forward[state as usize].arc);
            state = forward[state as usize].previous;
        }
        if forward[state as usize].seed_edge != usize::MAX {
            scratch.edges.push(forward[state as usize].seed_edge);
        }
        CchGraph::unpack(metric, &mut scratch.shortcuts, &mut scratch.edges);
        state = meeting;
        let backward = self.targets[target].labels.get().unwrap();
        loop {
            let label = backward[backward
                .binary_search_by_key(&state, |label| label.state)
                .unwrap()];
            if label.arc == u32::MAX {
                break;
            }
            scratch.shortcuts.push(label.arc as usize);
            state = label.previous;
        }
        scratch.shortcuts.reverse();
        CchGraph::unpack(metric, &mut scratch.shortcuts, &mut scratch.edges);
        let mut node = source.start;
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
        // As `CchGraph::find_path_in`: no path rather than a walk off the target (`TRAFFIC-47`).
        let end = self.targets[target].key.0;
        debug_assert_eq!(node, end);
        if node != end {
            scratch.nodes.clear();
            return None;
        }
        Some((cost, &scratch.nodes))
    }
}

impl CchGraph {
    // The reachable labels of the backward search from target `(node, context)` under `mask`,
    // in ascending state order; none for a node this hierarchy does not hold.
    fn target_labels(
        &self,
        (node, context): (u32, usize),
        mask: u8,
        scratch: &mut SearchData,
    ) -> Box<[TargetRecord]> {
        if node as usize >= self.states.len() || self.parent.is_empty() {
            return Box::default();
        }
        if scratch.records.len() < self.parent.len() {
            scratch.prepare(self.parent.len());
        }
        scratch.clear();
        self.seed_target(node, context, scratch);
        self.sweep_up(
            &self.profiles[self.profile_for_mask[mask as usize] as usize],
            scratch,
            true,
        );
        let reached = |&state: &u32| {
            let label = scratch.records[state as usize];
            (label.cost < f32::MAX).then_some(TargetRecord {
                state,
                cost: label.cost,
                metres: label.metres,
                // `usize::MAX` narrows to `u32::MAX`; the arcs of a hierarchy fit well below.
                arc: label.arc as u32,
                previous: label.previous,
            })
        };
        // Counted first, so the kept labels are the search's only allocation.
        let mut labels = Vec::with_capacity(scratch.order.iter().filter_map(reached).count());
        labels.extend(scratch.order.iter().filter_map(reached));
        labels.into_boxed_slice()
    }
}

#[cfg(any(test, feature = "test-support"))]
impl CchBucketSource {
    /// Counts retained buffers for allocation regression tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn capacities(&self) -> [usize; 2] {
        [
            self.forward.records.capacity(),
            self.forward.order.capacity(),
        ]
    }
}
