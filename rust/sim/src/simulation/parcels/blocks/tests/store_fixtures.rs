// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `store` that other test modules use too.

use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::roadbed::{RoadbedRestore, RoadbedSystem};
use crate::simulation::network::roadbed::fixtures::finalize;
use crate::simulation::parcels::blocks::{WorldFrame, blocks_from_roads};
use crate::simulation::parcels::blocks::bench::{CityStreet, city_variant, commit_roads};
use crate::simulation::parcels::blocks::store::{BlockStore, StoreCounters};
use crate::simulation::parcels::blocks::tests::{Layout, closed_blocks};

// A road graph with its roadbed and its store, edited as the game edits roads.
pub(super) struct Town {
    pub(super) l: Layout,
    pub(super) roadbed: RoadbedSystem,
    pub(super) world: WorldFrame,
    pub(super) store: BlockStore,
    // what each edit replaced, for undo
    undone: Vec<(RegionGraph, RoadbedRestore)>,
    // whether the store adopts and is checked after every edit, or only when asked
    pub(super) one_by_one: bool,
    // how many edits the store was told of
    pub(super) edits: usize,
    // whether the chains must link after every edit, so that the store follows by its parts
    pub(super) regular: bool,
}

impl Town {
    pub(super) fn of(mut l: Layout, world: WorldFrame, one_by_one: bool) -> Town {
        finalize(&mut l.graph);
        let mut roadbed = RoadbedSystem::new(512.0);
        roadbed.compile_dirty(&l.graph);
        let mut town = Town {
            l,
            roadbed,
            world,
            store: BlockStore::new(world),
            undone: Vec::new(),
            one_by_one,
            edits: 0,
            regular: true,
        };
        let rebuilt = town.roadbed.take_rebuilt_owners();
        town.store.note_rebuilt(&town.l.graph, &rebuilt);
        town.check();
        town
    }

    // One road edit: `change` edits the graph's records; the graph is laid out, every edge
    // whose record changed and its end nodes are marked, and the roadbed compiles and installs
    // their pieces as a commit does (`bench::commit_roads`, which the benchmark shares). The
    // store is told what the roadbed rebuilt.
    pub(super) fn edit(&mut self, change: impl FnOnce(&mut Layout)) {
        let before = self.l.graph.clone();
        change(&mut self.l);
        finalize(&mut self.l.graph);
        let restore = commit_roads(&before, &self.l.graph, &mut self.roadbed);
        self.undone.push((before, restore));
        self.tell();
    }

    #[cfg(test)]
    // Undoes the last edit as the game does: the graph's records go back and the roadbed swaps
    // the replaced pieces back.
    pub(super) fn undo(&mut self) {
        let (graph, restore) = self.undone.pop().expect("an edit to undo");
        assert!(self.roadbed.can_restore(&restore));
        self.roadbed.restore(&restore);
        self.l.graph = graph;
        self.tell();
    }

    #[cfg(test)]
    // Sets or clears the no-build flag of `edge`: no piece is rebuilt.
    pub(super) fn flag(&mut self, edge: usize, closed: bool) {
        self.l.graph.edge_mut(edge).no_building_spawn = closed;
        self.store.note_edge(&self.l.graph, edge);
        self.edits += 1;
        if self.one_by_one {
            self.check();
        }
    }

    fn tell(&mut self) {
        let rebuilt = self.roadbed.take_rebuilt_owners();
        assert!(!rebuilt.all, "an edit rebuilds its own pieces only");
        self.store.note_rebuilt(&self.l.graph, &rebuilt);
        self.edits += 1;
        if self.one_by_one {
            self.check();
        }
    }

    // Brings the store up to date and compares it with blocks from nothing, whole. Returns
    // what the update did.
    pub(super) fn check(&mut self) -> StoreCounters {
        let did = self.store.update(&self.l.graph, &self.roadbed);
        // the store's chains are the roadbed's: it was told of every piece that changed
        if self.store.irregular().is_none() {
            let stale = self.store.stale_pieces(&self.l.graph, &self.roadbed);
            assert_eq!(stale, [], "after edit {}", self.edits);
        }
        let from_nothing = blocks_from_roads(&self.l.graph, &self.roadbed, &self.world);
        let stored = self.store.road_blocks();
        assert_eq!(
            (stored.blocks.len(), stored.defects.len()),
            (from_nothing.blocks.len(), from_nothing.defects.len()),
            "after edit {}",
            self.edits
        );
        for (index, (got, want)) in stored.blocks.iter().zip(&from_nothing.blocks).enumerate() {
            assert_eq!(got, want, "block {index} after edit {}", self.edits);
        }
        assert_eq!(stored.defects, from_nothing.defects);
        if self.regular {
            // the chains link, so the store followed the edit by its parts
            assert_eq!(
                (self.store.irregular(), &from_nothing.defects[..]),
                (None, &[][..]),
                "after edit {}",
                self.edits
            );
            assert_eq!(self.store.counters().full_rebuilds, 1);
        }
        // the roadbed the edits left is the roadbed of the graph
        let mut fresh = RoadbedSystem::new(512.0);
        fresh.compile_dirty(&self.l.graph);
        let again = blocks_from_roads(&self.l.graph, &fresh, &self.world);
        assert!(again == from_nothing, "after edit {}", self.edits);
        did
    }

    #[cfg(test)]
    pub(super) fn edge(&self, a: u32, b: u32) -> usize {
        edge_between(&self.l, a, b)
    }

    pub(super) fn closed(&self) -> usize {
        closed_blocks(&self.store.road_blocks()).len()
    }
}

#[cfg(test)]
pub(super) fn edge_between(l: &Layout, a: u32, b: u32) -> usize {
    (l.graph.get_edge_between_nodes(a, b))
        .or_else(|| l.graph.get_edge_between_nodes(b, a))
        .expect("a road between the nodes")
}

// The store's counts for one street drawn from `edge` across a block of `city`, in the graph
// with its far half removed (`scale` 0), as it is (1) or doubled (2), with the count of blocks
// before the edit. `None` where the edge is gone, the street cannot be drawn, or the block does
// not lie inside the town: no closed block is added, or a cell of large land is made.
pub fn street_counts(
    city: &RegionGraph,
    world: WorldFrame,
    edge: usize,
    scale: u32,
    shift: f32,
) -> Option<(StoreCounters, usize)> {
    let graph = city_variant(city, scale, shift);
    if graph.get_edge(edge).is_none_or(|e| e.deleted) {
        return None;
    }
    let mut town = Town::of(Layout { graph }, world, false);
    let (blocks, closed) = (town.store.road_blocks().blocks.len(), town.closed());
    let mut drawn = None;
    town.edit(|l| drawn = CityStreet::Through.draw(&mut l.graph, edge));
    drawn?;
    let did = town.check();
    let inside = town.closed() == closed + 1 && did.cells_marked == 0;
    if !inside {
        // a record's candidate that is not inside the town: said, and the next one is tried
        let now = town.closed();
        eprintln!(
            "PARCEL06_STORE_LOCAL_SKIP edge {edge} scale {scale}: {closed} -> {now}, {did:?}"
        );
    }
    inside.then_some((did, blocks))
}

// The store's counts for a street drawn out of `city` from `edge` on its west edge, in the
// graph with its far half removed (`scale` 0), as it is (1) or doubled (2). `None` where the
// street cannot be drawn or makes no cell of large land again (it is not on the edge).
pub fn edge_counts(
    city: &RegionGraph,
    world: WorldFrame,
    edge: usize,
    scale: u32,
    shift: f32,
) -> Option<StoreCounters> {
    let graph = city_variant(city, scale, shift);
    if graph.get_edge(edge).is_none_or(|e| e.deleted) {
        return None;
    }
    let mut town = Town::of(Layout { graph }, world, false);
    let mut drawn = None;
    town.edit(|l| drawn = CityStreet::Out.draw(&mut l.graph, edge));
    drawn?;
    let did = town.check();
    (did.cells_marked > 0 && did.full_rebuilds == 0).then_some(did)
}
