// SPDX-License-Identifier: GPL-3.0-or-later

//! The road tool's versioned context (`ROAD-68-E`): the immutable view the simulation publishes
//! after each edit without copying the city, and the preview's private graph replica, kept equal
//! to the live graph by copying only the records whose pieces the roadbed rebuilt.
//!
//! The view shares the terrain and water copies until their own keys change, shares the
//! roadbed in `O(1)`, and takes its graph from the routing rebuild's immutable copy after a
//! commit (the one graph copy a commit makes, for the CCH job). The replica follows by
//! [`RegionGraph::restore_undo_delta_local`] of the rebuilt owners' records, in publication
//! order. Docs: `docs/roads.md` "Preview, commit, undo and load".

use std::sync::{Arc, Mutex, RwLock};

use super::road_preview::{RoadPreview, RoadToolQuerySnapshot, road_tool_snapshot_from_core};
use super::road_terrain_inputs::RoadTerrainInputs;
use super::road_tool_land::RoadToolLand;
use super::state::SimCore;
use crate::simulation::network::graph::{RegionGraph, RegionGraphUndoDelta};

/// What the simulation last published to the road tool, and when.
#[derive(Default)]
pub(crate) struct RoadToolPublisher {
    /// The land the hover preview takes (`ZONE-09`), published apart from the view.
    pub(crate) land: super::road_tool_land::RoadToolLandPublisher,
    sequence: u64,
    published: Option<PublishedView>,
    // An immutable copy of the live graph an editor already made for its routing rebuild,
    // offered to the next publication of the same command.
    offered_graph: Option<Arc<RegionGraph>>,
}

impl RoadToolPublisher {
    /// Offers the routing rebuild's graph copy to the publication that ends the same command
    /// (undo, bulldoze), so the view shares it instead of copying the graph again. The command
    /// must not change the graph after the copy; debug builds check the copy at publication.
    pub(crate) fn offer_graph(&mut self, graph: Arc<RegionGraph>) {
        self.offered_graph = Some(graph);
    }
}

struct PublishedView {
    view: RoadToolQuerySnapshot,
    // The terrain and water copies' keys, as the published surface keys its copies (`ROAD-115`,
    // `ROAD-114`).
    terrain_key: (u64, u64),
    water_key: (u64, u64, u64),
    graph_counts: (usize, usize),
    role_revision: u64,
}

/// How the preview's replica follows one publication.
pub(crate) enum ReplicaSync {
    /// The graph did not change.
    Unchanged,
    /// Copy these records and counts from the live graph.
    Records(RegionGraphUndoDelta),
    /// Clone the view's graph: after a load, a clear or a full rebuild.
    Replace,
}

/// One publication of the road tool's view, in order.
pub(crate) struct RoadToolPublication {
    pub(crate) sequence: u64,
    pub(crate) view: RoadToolQuerySnapshot,
    pub(crate) replica: ReplicaSync,
    // The view the simulation published before, which it no longer holds; freed with the
    // context's and the shared view's predecessors off the publishing thread.
    retired: Option<RoadToolQuerySnapshot>,
}

// What one publication replaced: the previous views and, after a full replacement, the old
// replica. They may hold the last copies of a graph, a heightmap and a watermap, whose frees
// are `O(city)` and decide nothing, so `retire` frees them on the background pool instead of on
// the simulation thread under the road tool's locks (`ROAD-68-E`).
struct RetiredRoadToolState {
    views: [Option<RoadToolQuerySnapshot>; 3],
    replica: Option<RegionGraph>,
}

impl RetiredRoadToolState {
    // Frees everything on the background pool without waiting.
    fn retire(self) {
        if self.views.iter().any(Option::is_some) || self.replica.is_some() {
            crate::thread_pools::spawn(move || drop(self));
        }
    }
}

impl SimCore {
    /// Publishes the road tool's view of the current generation once the roadbed matches the
    /// graph; `None` while it is dirty (the rebuilt owners keep accumulating).
    ///
    /// The view keeps its graph when nothing changed, shares the copy an editor offered for its
    /// routing rebuild ([`RoadToolPublisher::offer_graph`]) and copies the live graph otherwise.
    /// Terrain and water are copied only when their keys changed (as the published surface keys
    /// them, `ROAD-115`, `ROAD-114`), shared with that surface's copies. Cost:
    /// `O(rebuilt owners' records + journaled cell entries * log entries)` plus those copies.
    pub(crate) fn publish_road_tool_view(&mut self) -> Option<RoadToolPublication> {
        self.publish_road_tool_view_with(false)
    }

    /// Publishes a committed edit's view with a fresh copy of the live graph, which the view
    /// shares and the caller keeps as the routing rebuild's input (D7, `ROAD-68-G`): the
    /// commit's one `O(city)` copy. Without a publication (a dirty roadbed) the copy is made
    /// alone.
    pub(crate) fn publish_committed_road_tool_view(
        &mut self,
    ) -> (Arc<RegionGraph>, Option<RoadToolPublication>) {
        match self.publish_road_tool_view_with(true) {
            Some(publication) => (Arc::clone(&publication.view.region_graph), Some(publication)),
            None => (Arc::new(self.region_graph.clone()), None),
        }
    }

    fn publish_road_tool_view_with(&mut self, copy_graph: bool) -> Option<RoadToolPublication> {
        let offered = self.road_tool_publisher.offered_graph.take();
        if !self.transit_network.roadbed.is_current() {
            return None;
        }
        // A committed edit's copy supersedes an offered one.
        let offered = offered.filter(|_| !copy_graph);
        let terrain_inputs = self.refresh_road_terrain_inputs();
        #[cfg(debug_assertions)]
        if let Some(graph) = &offered {
            assert_replica_matches(graph, &self.region_graph);
        }
        let rebuilt = self.transit_network.roadbed.take_rebuilt_owners();
        // The parcel book's tap (`PARCEL-06` round W1): the same record, read and left to the
        // consumers below. A commit's job brings the block store up to date (`commit_tail`);
        // every other edit does here, as parking reconciles in place on that path.
        let (graph, roadbed) = (&self.region_graph, &self.transit_network.roadbed);
        self.parcels.note_rebuilt(graph, &rebuilt, roadbed.generation());
        if !copy_graph {
            self.parcels.update_in_place(graph, roadbed);
        }
        let parking_edges = if rebuilt.all {
            (0..self.region_graph.edge_count()).collect()
        } else {
            rebuilt.edges.clone()
        };
        if copy_graph {
            self.defer_parking_frontages(&parking_edges);
        } else {
            self.reconcile_parking_frontages(&parking_edges);
        }
        let terrain_key = self.terrain_copy_key();
        let water_key = self.water_copy_key();
        let graph_counts = (
            self.region_graph.node_count(),
            self.region_graph.edge_count(),
        );
        let role_revision = self.region_graph.node_role_revision();
        // The terrain and water copies the per-frame queries' surface shares (`CODE-26`), made
        // only when a kept view's are out of date.
        let published = self.road_tool_publisher.published.as_ref();
        let terrain_copy = published
            .is_some_and(|previous| previous.terrain_key != terrain_key)
            .then(|| self.shared_terrain_copy());
        let published = self.road_tool_publisher.published.as_ref();
        let water_copy = published
            .is_some_and(|previous| previous.water_key != water_key)
            .then(|| self.shared_water_copy());
        let previous = self.road_tool_publisher.published.take();
        let (view, replica) = match &previous {
            Some(previous) if !rebuilt.all && previous.role_revision == role_revision => {
                let graph_changed = !rebuilt.is_empty() || previous.graph_counts != graph_counts;
                let terrain_changed = previous.terrain_key != terrain_key;
                let water_changed = previous.water_key != water_key;
                let copy_graph = copy_graph || (offered.is_none() && graph_changed);
                let zoning_grid = self
                    .zoning
                    .cells
                    .road_grid_snap(f64::from(self.config.zone_cell_m));
                let (graph, roadbed) = (&self.region_graph, &self.transit_network.roadbed);
                let shared = || {
                    let replica = if graph_changed {
                        let nodes = rebuilt.nodes.iter().copied().collect();
                        let edges = rebuilt.edges.iter().copied().collect();
                        ReplicaSync::Records(graph.capture_undo_for_local_topology(edges, nodes))
                    } else {
                        ReplicaSync::Unchanged
                    };
                    let region_graph = match offered {
                        Some(graph) => graph,
                        // The commit's copy, on the pool beside the cell follow (`ROAD-68-G`
                        // part 7).
                        None if copy_graph => Arc::new(graph.clone_on_pool()),
                        None => Arc::clone(&previous.view.region_graph),
                    };
                    let terrain = match terrain_copy {
                        Some(terrain) if terrain_changed => terrain,
                        _ => Arc::clone(&previous.view.terrain),
                    };
                    let water = match water_copy {
                        Some(water) if water_changed => water,
                        _ => Arc::clone(&previous.view.water),
                    };
                    (replica, region_graph, Arc::new(roadbed.snapshot()), terrain, water)
                };
                // The view's cell copy follows the live store's journal.
                let mut cells = previous.view.cells.clone();
                let live_cells = &mut self.zoning.cells;
                let mut follow = || cells.follow(live_cells);
                // A copy of city-sized state takes longer than the follow, which then runs
                // beside it on the shared pool and costs the publication nothing (`ROAD-68-E`
                // round 7). Neither side waits for a pure job. Without a copy both are short and
                // run here, as entering the pool from outside it would cost more.
                let ((replica, region_graph, roadbed, terrain, water), ()) =
                    if copy_graph || terrain_changed || water_changed {
                        crate::thread_pools::install(|| rayon::join(shared, follow))
                    } else {
                        (shared(), follow())
                    };
                // Debug tests check that the copy is exact at every publication.
                #[cfg(all(test, debug_assertions))]
                assert_eq!(cells.state_digest(), self.zoning.cells.state_digest());
                let view = RoadToolQuerySnapshot {
                    zoning_grid,
                    terrain,
                    region_graph,
                    roadbed,
                    water,
                    road_mesh_chunks: self.cached_road_mesh_chunks.clone(),
                    road_mesh_generation: self.road_mesh_lane_generation,
                    road_mesh_surface_generation: self.cached_road_mesh_generation,
                    terrain_inputs,
                    cells,
                    surface_generation: self.road_tool_surface_generation,
                    terrain_query_index: self.terrain_query_index.clone(),
                };
                (view, replica)
            }
            _ => {
                let mut view = road_tool_snapshot_from_core(self)?;
                // The view took a whole copy of the cell store, and of the graph, which a
                // committed edit's caller shares.
                self.zoning.cells.clear_journal();
                if let Some(graph) = offered {
                    view.region_graph = graph;
                }
                (view, ReplicaSync::Replace)
            }
        };
        self.road_tool_publisher.sequence += 1;
        self.road_tool_publisher.published = Some(PublishedView {
            view: view.clone(),
            terrain_key,
            water_key,
            graph_counts,
            role_revision,
        });
        Some(RoadToolPublication {
            sequence: self.road_tool_publisher.sequence,
            view,
            replica,
            retired: previous.map(|previous| previous.view),
        })
    }
}

/// The road tool's shared state on the Godot side: the view that cursor, hover and terrain jobs
/// read, and the preview's context. Publications arrive from the simulation thread and from
/// Godot-thread edits; each takes effect only if it is newer than the context's.
pub(crate) struct RoadToolShared {
    pub(crate) view: RwLock<RoadToolQuerySnapshot>,
    pub(crate) context: Mutex<RoadPreviewContext>,
    // The latest land (`ZONE-09`), which the simulation thread publishes after any frame that
    // changed it; held only to swap or share one `Arc`, so neither side waits on a preview.
    land: Mutex<Arc<RoadToolLand>>,
}

impl RoadToolShared {
    /// Captures the shared state from a first view (one graph copy for the replica).
    #[cfg(test)]
    pub(crate) fn new(view: RoadToolQuerySnapshot) -> Self {
        Self {
            context: Mutex::new(RoadPreviewContext::capture(view.clone())),
            view: RwLock::new(view),
            land: Mutex::default(),
        }
    }

    /// Captures the shared state from a publication, keeping its sequence so the next
    /// publication follows by records instead of replacing the replica.
    pub(crate) fn from_publication(publication: RoadToolPublication) -> Self {
        let mut context = RoadPreviewContext::capture(publication.view.clone());
        context.sequence = publication.sequence;
        Self {
            context: Mutex::new(context),
            view: RwLock::new(publication.view),
            land: Mutex::default(),
        }
    }

    /// Takes a newer land; an older one, published out of order, is dropped. O(1) under the
    /// slot's lock; the replaced land is freed after it.
    pub(crate) fn publish_land(&self, land: Arc<RoadToolLand>) {
        let mut slot = self.land.lock().expect("road tool land lock poisoned");
        let replaced = if land.sequence() > slot.sequence() {
            std::mem::replace(&mut *slot, land)
        } else {
            land
        };
        drop(slot);
        drop(replaced);
    }

    /// The latest land. O(1).
    pub(crate) fn land(&self) -> Arc<RoadToolLand> {
        Arc::clone(&self.land.lock().expect("road tool land lock poisoned"))
    }

    /// The latest preview when it was made for exactly this stroke.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn preview_for(
        &self,
        points: &[godot::prelude::Vector3],
        fwd_lanes: i32,
        bkw_lanes: i32,
        snap_to_existing_roads: bool,
        profile: crate::simulation::network::road_edit::RoadProfile,
        stroke: (
            Option<crate::simulation::network::graph::RoadMedian>,
            crate::simulation::network::graph::RoadParking,
            crate::simulation::network::road_types::RoadAttributes,
        ),
    ) -> Option<Arc<RoadPreview>> {
        let context = self
            .context
            .lock()
            .expect("road tool context lock poisoned");
        context
            .last_preview
            .as_ref()
            .filter(|preview| {
                preview.is_for(
                    points,
                    fwd_lanes,
                    bkw_lanes,
                    snap_to_existing_roads,
                    profile,
                    stroke,
                )
            })
            .cloned()
    }

    /// Applies a publication to the context and, when it was newer, to the view. Terrain inputs
    /// newer than the publication's (published since by [`Self::publish_terrain_inputs`]) stay.
    /// The replaced views are swapped out under the locks and freed on the background pool.
    pub(crate) fn publish(&self, mut publication: RoadToolPublication) {
        let mut retired = RetiredRoadToolState {
            views: [publication.retired.take(), None, None],
            replica: None,
        };
        let mut context = self
            .context
            .lock()
            .expect("road tool context lock poisoned");
        if let Some((view, replica)) = context.follow(&publication) {
            publication.view.terrain_inputs = context.view.terrain_inputs.clone();
            let shared = std::mem::replace(
                &mut *self.view.write().expect("road tool view lock poisoned"),
                publication.view,
            );
            retired.views[1] = Some(view);
            retired.views[2] = Some(shared);
            retired.replica = replica;
        } else {
            retired.views[1] = Some(publication.view);
        }
        drop(context);
        retired.retire();
    }

    /// Takes newer terrain inputs into the context and the view, between publications: the
    /// Godot thread publishes them when it drains terrain payload jobs while patches are noted,
    /// so the next preview reads them as the commit will (`ROAD-68-E`).
    pub(crate) fn publish_terrain_inputs(&self, inputs: RoadTerrainInputs) {
        let mut context = self
            .context
            .lock()
            .expect("road tool context lock poisoned");
        if inputs.revision <= context.view.terrain_inputs.revision {
            return;
        }
        context.view.terrain_inputs = inputs.clone();
        self.view
            .write()
            .expect("road tool view lock poisoned")
            .terrain_inputs = inputs;
    }
}

/// The road tool's private, mutable copy of the published graph, plus the view it belongs to.
/// A preview applies its plan to the replica, compiles, and restores it (`ROAD-68-E`).
pub(crate) struct RoadPreviewContext {
    pub(crate) view: RoadToolQuerySnapshot,
    pub(crate) replica: RegionGraph,
    sequence: u64,
    // The latest preview; a click on the same stroke submits it with the commit.
    pub(crate) last_preview: Option<Arc<RoadPreview>>,
    // The roadbed builders' buffers, reused by every pose's compile (guardrail: per-pose
    // scratch lives in the preview context).
    pub(crate) roadbed_scratch: crate::simulation::network::roadbed::RoadbedScratch,
    // The graded tiles the preview shows, the latest pose's still to stage and their buffers
    // (`TERRAIN-07-E`, T27 (d)): a frame stages a bounded share, adopting shown tiles whose
    // inputs equal the pose's. The shown tiles are kept across publications: inputs, not the
    // view's generation, decide reuse.
    pub(crate) graded: crate::nodes::sim::core::GradedPreview,
    /// The land the preview takes (`ZONE-09`): [`RoadToolShared::land`] at the pose.
    pub(crate) land: Arc<RoadToolLand>,
    // The batch preview's tier 2 (`ROAD-112` round G1), dropped with the view it was made on.
    // The replica equals the view's graph between its frames.
    pub(super) batch: Option<super::road_batch::BatchPreview>,
}

impl RoadPreviewContext {
    /// Captures a context from a view, copying its graph once: the activation capture, measured
    /// separately from any pose (`O(city)`).
    pub(crate) fn capture(view: RoadToolQuerySnapshot) -> Self {
        Self {
            replica: (*view.region_graph).clone(),
            view,
            sequence: 0,
            last_preview: None,
            roadbed_scratch: Default::default(),
            graded: Default::default(),
            land: Default::default(),
            batch: None,
        }
    }

    /// Follows one publication, as [`Self::follow`] does, and frees what it replaced in place.
    #[cfg(test)]
    pub(crate) fn apply(&mut self, publication: &RoadToolPublication) -> bool {
        self.follow(publication).is_some()
    }

    /// Follows one publication and returns the view it replaced, with the old replica when the
    /// publication replaced it; `None` when the publication is older than the context, which
    /// ignores it. A publication that skips one replaces the replica from its view.
    pub(crate) fn follow(
        &mut self,
        publication: &RoadToolPublication,
    ) -> Option<(RoadToolQuerySnapshot, Option<RegionGraph>)> {
        if publication.sequence <= self.sequence {
            return None;
        }
        let in_order = publication.sequence == self.sequence + 1;
        let replaced_replica = match &publication.replica {
            ReplicaSync::Unchanged if in_order => None,
            ReplicaSync::Records(records) if in_order => {
                self.replica.restore_undo_delta_local(records);
                None
            }
            _ => Some(std::mem::replace(
                &mut self.replica,
                (*publication.view.region_graph).clone(),
            )),
        };
        let newer_terrain = (self.view.terrain_inputs.revision
            > publication.view.terrain_inputs.revision)
            .then(|| self.view.terrain_inputs.clone());
        let replaced = std::mem::replace(&mut self.view, publication.view.clone());
        if let Some(inputs) = newer_terrain {
            self.view.terrain_inputs = inputs;
        }
        self.sequence = publication.sequence;
        self.last_preview = None;
        self.batch = None;
        self.graded.supersede();
        #[cfg(debug_assertions)]
        assert_replica_matches(&self.replica, &self.view.region_graph);
        Some((replaced, replaced_replica))
    }
}

// Debug builds check that the replica equals the published graph in every value the road
// tool's plans and pieces read. `O(city)`, like the demand pass's book fingerprints.
#[cfg(debug_assertions)]
fn assert_replica_matches(replica: &RegionGraph, published: &RegionGraph) {
    assert_eq!(
        replica.node_count(),
        published.node_count(),
        "replica nodes"
    );
    assert_eq!(
        replica.edge_count(),
        published.edge_count(),
        "replica edges"
    );
    assert_eq!(
        replica.node_adjacency_count(),
        published.node_adjacency_count(),
        "replica adjacency"
    );
    for node in 0..replica.node_adjacency_count().min(replica.node_count()) as u32 {
        let (a, b) = (replica.node(node), published.node(node));
        assert!(
            a.pos == b.pos
                && a.node_type == b.node_type
                && a.crosswalk_overrides == b.crosswalk_overrides
                && replica.get_valid_node(node) == published.get_valid_node(node)
                && replica.node_adjacency(node) == published.node_adjacency(node),
            "replica node {node} differs from the published graph"
        );
    }
    for edge in 0..replica.edge_count() {
        let (a, b) = (replica.edge(edge), published.edge(edge));
        if a.deleted && b.deleted {
            continue;
        }
        assert!(
            a.start_node == b.start_node
                && a.end_node == b.end_node
                && a.primary_type == b.primary_type
                && a.allowed_types == b.allowed_types
                && a.class == b.class
                && a.width == b.width
                && a.fwd_lanes == b.fwd_lanes
                && a.bkw_lanes == b.bkw_lanes
                && a.start_clip == b.start_clip
                && a.end_clip == b.end_clip
                && a.geometry == b.geometry
                && a.physical_geometry == b.physical_geometry
                && a.deleted == b.deleted,
            "replica edge {edge} differs from the published graph"
        );
    }
}

#[cfg(test)]
mod tests {
    use crate::nodes::sim::core::{CityTreasury, SimCore};
    use crate::simulation::core::config::WorldConfig;

    // `ROAD-115`: a replaced world may hold a heightmap at the same source generation as the old
    // one. The view keys its terrain copy as the published surface does (world epoch and source
    // generation), so a publication after the replacement carries the new world's terrain. The
    // shipped loads also rebuild the roadbed whole, which sends their first publication down the
    // full copy; this replacement keeps the roadbed, so only the key can tell the worlds apart.
    #[test]
    fn the_road_tool_view_follows_a_replaced_world_at_an_equal_terrain_generation() {
        let config = WorldConfig::new(128.0, 128.0, 40.0, 10.0);
        let mut core = SimCore {
            treasury: CityTreasury::new(0.0),
            terrain_dirty: false,
            water_dirty: false,
            benchmark_mode: true,
            ..SimCore::new(config)
        };
        let blank = core.heightmap.clone();
        core.heightmap.set_height(2, 2, 3.0);
        core.transit_network.rebuild_roadbed(&core.region_graph);
        core.publish_road_tool_view().expect("current roadbed");
        let publication = core.publish_road_tool_view().expect("current roadbed");
        assert_eq!(publication.view.terrain.get_height(2, 2), 3.0);

        // The new world: the same edit count, another height.
        let mut replaced = blank;
        replaced.set_height(2, 2, 7.0);
        assert_eq!(
            replaced.source_generation(),
            core.heightmap.source_generation(),
            "the source generation alone cannot tell the worlds apart"
        );
        core.heightmap = replaced;
        core.world_epoch = core.world_epoch.wrapping_add(1);
        let publication = core.publish_road_tool_view().expect("current roadbed");
        assert_eq!(publication.view.terrain.get_height(2, 2), 7.0);
        assert!(std::sync::Arc::ptr_eq(
            &publication.view.terrain,
            &core.shared_terrain_copy()
        ));
    }
}
