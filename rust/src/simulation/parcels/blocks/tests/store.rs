// SPDX-License-Identifier: GPL-3.0-or-later

//! The block store against blocks from nothing (`docs/parcels.md` section 3.15, row B4).
//!
//! A [`Town`] is a road graph with its roadbed and a store. Every edit goes the way a road
//! commit goes: the graph's records change, the roadbed compiles the pieces of the changed
//! records and installs them, and the store is told the owners the roadbed rebuilt. After each
//! edit the store's blocks must be the pure function's on the edited graph, whole: outlines,
//! kinds, sides, keys and defects.

use super::super::store::{BlockStore, StoreCounters};
use super::holes::{grid_town, layout_of, positive_world};
use super::split::{bends_town, town_point};
use super::*;
use crate::nodes::sim::core::PopulatedCity;
use crate::simulation::network::roadbed::{PieceId, RoadbedRestore};
use crate::simulation::network::roundabouts::{
    RoundaboutLayout, RoundaboutRequest, RoundaboutSite, default_diameter_m,
};
use crate::simulation::network::topology::split_edge_graph;
use crate::simulation::network::types::{EdgeClass, TransitType};

// A road graph with its roadbed and its store, edited as the game edits roads.
struct Town {
    l: Layout,
    roadbed: RoadbedSystem,
    world: WorldFrame,
    store: BlockStore,
    // what each edit replaced, for undo
    undone: Vec<(RegionGraph, RoadbedRestore)>,
    // whether the store adopts and is checked after every edit, or only when asked
    one_by_one: bool,
    // how many edits the store was told of
    edits: usize,
    // whether the chains must link after every edit, so that the store follows by its parts
    regular: bool,
}

impl Town {
    fn of(mut l: Layout, world: WorldFrame, one_by_one: bool) -> Town {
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
    // their pieces as a commit does. The store is told what the roadbed rebuilt.
    fn edit(&mut self, change: impl FnOnce(&mut Layout)) {
        let before = self.l.graph.clone();
        change(&mut self.l);
        finalize(&mut self.l.graph);
        let graph = &self.l.graph;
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
            self.roadbed.mark_edge_dirty(edge);
            for record in [Some(now), was].into_iter().flatten() {
                for node in [record.start_node, record.end_node] {
                    self.roadbed.mark_node_dirty(graph.get_valid_node(node));
                    self.roadbed.mark_node_dirty(node);
                }
            }
        }
        let delta = self.roadbed.compile_delta(&self.l.graph);
        let (_, restore) = self.roadbed.install(&delta);
        self.undone.push((before, restore));
        self.tell();
    }

    // Undoes the last edit as the game does: the graph's records go back and the roadbed swaps
    // the replaced pieces back.
    fn undo(&mut self) {
        let (graph, restore) = self.undone.pop().expect("an edit to undo");
        assert!(self.roadbed.can_restore(&restore));
        self.roadbed.restore(&restore);
        self.l.graph = graph;
        self.tell();
    }

    // Sets or clears the no-build flag of `edge`: no piece is rebuilt.
    fn flag(&mut self, edge: usize, closed: bool) {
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
    fn check(&mut self) -> StoreCounters {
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

    fn edge(&self, a: u32, b: u32) -> usize {
        edge_between(&self.l, a, b)
    }

    fn closed(&self) -> usize {
        closed_blocks(&self.store.road_blocks()).len()
    }
}

fn edge_between(l: &Layout, a: u32, b: u32) -> usize {
    (l.graph.get_edge_between_nodes(a, b))
        .or_else(|| l.graph.get_edge_between_nodes(b, a))
        .expect("a road between the nodes")
}

fn new_node(l: &mut Layout, x: f64, z: f64) -> u32 {
    (l.graph).add_node(point(x as f32, z as f32, false), NodeType::Junction)
}

// Splits `edge` in the middle of its control segment `segment`, at a new node. The first half
// keeps the edge's id (`split_edge_graph`).
fn split(l: &mut Layout, edge: usize, segment: usize) -> u32 {
    let geometry = &l.graph.edge(edge).geometry;
    let at = (geometry[segment] + geometry[segment + 1]) / 2.0;
    let node = l.graph.add_node(at, NodeType::Junction);
    split_edge_graph(&mut l.graph, edge, segment, node, None).expect("a split clear of the ends");
    node
}

// Splits the road between `a` and `b` at the middle of its line.
fn split_between(l: &mut Layout, a: u32, b: u32) -> u32 {
    let edge = edge_between(l, a, b);
    let segment = (l.graph.edge(edge).geometry.len() - 1) / 2;
    split(l, edge, segment)
}

// A roundabout in place of the junction `node`, of the default diameter, as the edit installs
// it: ring nodes and edges, the arms cut and moved to the ring, the old node retired.
fn roundabout(l: &mut Layout, node: u32) {
    let request = RoundaboutRequest {
        site: RoundaboutSite::Junction(node),
        diameter_m: default_diameter_m(1),
    };
    let plan = RoundaboutLayout::prepare(&l.graph, request).expect("a ring fits the junction");
    plan.apply(&mut l.graph);
}

// The edits of the list on the block of four streets (corners [10] (0, 0), [11] (120, 0),
// [13] (0, 80), [14] (120, 80), stubs of 60 m beyond each corner; the world's cell lines
// `x = 0` and `z = 0` run through it).
fn four_streets_edits(t: &mut Town) {
    assert_eq!(t.closed(), 1);
    // a split of the south street: a joint
    let mut south = 0;
    t.edit(|l| south = split_between(l, 10, 11));
    // a street through the block
    let street = |l: &mut Layout| {
        let north = split_between(l, 13, 14);
        l.road(south, north);
    };
    t.edit(street);
    // undone, and drawn again
    t.undo();
    t.edit(street);
    let through = t.l.graph.edge_count() - 1;
    // the no-build flag on the west street, set and cleared
    let west = t.edge(10, 13);
    t.flag(west, true);
    t.flag(west, false);
    // the street bulldozed
    t.edit(|l| l.graph.delete_edge_locally(through));
    // a dead-end road into the block, then lengthened: its old end becomes a joint
    let mut end = 0;
    t.edit(|l| {
        end = new_node(l, 60.0, 30.0);
        l.road(south, end);
    });
    t.edit(|l| {
        let longer = new_node(l, 60.0, 55.0);
        l.road(end, longer);
    });
    // the east stubs' ends joined: large land becomes a closed block
    t.edit(|l| {
        l.road(21, 23);
    });
    // a bridge between the west stubs' ends
    t.edit(|l| {
        l.road_with(20, 22, |edge| edge.class = EdgeClass::Bridge);
    });
    // a road on across the cell line `x = 512`
    t.edit(|l| {
        let far = new_node(l, 700.0, 0.0);
        l.road(21, far);
    });
    // a roundabout in place of the north-east corner
    t.edit(|l| roundabout(l, 14));
}

// The same list on the grid town: nodes `1 + i + 3 j` at `(150 + 100 i, 150 + 80 j)`, four
// blocks inside one world cell.
fn grid_town_edits(t: &mut Town) {
    assert_eq!(t.closed(), 4);
    // a street through the south-west block
    let (mut south, mut middle) = (0, 0);
    t.edit(|l| {
        south = split_between(l, 1, 2);
        middle = split_between(l, 4, 5);
        l.road(south, middle);
    });
    // a split of a street on the town's edge: a joint
    t.edit(|l| {
        split_between(l, 2, 3);
    });
    // a street between two blocks bulldozed, and that undone
    let inner = t.edge(5, 6);
    t.edit(|l| l.graph.delete_edge_locally(inner));
    t.undo();
    // the no-build flag on a street of the town's edge
    let north = t.edge(7, 8);
    t.flag(north, true);
    t.flag(north, false);
    // a dead-end road into the north-west block, then lengthened
    let mut end = 0;
    t.edit(|l| {
        end = new_node(l, 200.0, 262.0);
        l.road(middle, end);
    });
    t.edit(|l| {
        let longer = new_node(l, 200.0, 285.0);
        l.road(end, longer);
    });
    // two stubs east of the town and a bridge between their ends
    let (mut p, mut q) = (0, 0);
    t.edit(|l| {
        p = new_node(l, 430.0, 150.0);
        q = new_node(l, 430.0, 310.0);
        l.road(3, p);
        l.road(9, q);
    });
    t.edit(|l| {
        l.road_with(p, q, |edge| edge.class = EdgeClass::Bridge);
    });
    // three sides west of the town, then the fourth: large land becomes a closed block
    let (mut r, mut s) = (0, 0);
    t.edit(|l| {
        r = new_node(l, 60.0, 150.0);
        s = new_node(l, 60.0, 310.0);
        l.road(1, r);
        l.road(7, s);
    });
    t.edit(|l| {
        l.road(r, s);
    });
    // a road on across the cell line `x = 512`
    t.edit(|l| {
        let far = new_node(l, 640.0, 310.0);
        l.road(q, far);
    });
    // a roundabout in place of the town's middle junction
    t.edit(|l| roundabout(l, 5));
}

// The same list on the town with bends: node `1 + 12 ring + radial` stands on ring `ring`
// where radial street `radial` crosses it.
fn bends_town_edits(t: &mut Town) {
    let at = |ring: u32, radial: u32| 1 + ring * 12 + radial % 12;
    let degrees = |radial: u32| 7.0 + 30.0 * f64::from(radial);
    assert_eq!(t.closed(), 38);
    // a street through a block of the outer band, between two curved streets
    t.edit(|l| {
        let inner = split_between(l, at(2, 1), at(2, 2));
        let outer = split_between(l, at(3, 1), at(3, 2));
        l.road(inner, outer);
    });
    // a split of a curved street: a joint
    t.edit(|l| {
        split_between(l, at(0, 5), at(0, 6));
    });
    // a radial street of the inner band bulldozed, and that undone
    let radial = t.edge(at(0, 3), at(1, 3));
    t.edit(|l| l.graph.delete_edge_locally(radial));
    t.undo();
    // the no-build flag on a street of the outer ring
    let ring = t.edge(at(3, 7), at(3, 8));
    t.flag(ring, true);
    t.flag(ring, false);
    // the dead-end road in the middle lengthened towards the centre
    let end = (0..t.l.graph.node_count() as u32)
        .find(|&node| {
            let p = t.l.graph.node(node).pos;
            let want = town_point(60.0, degrees(9));
            (f64::from(p.x) - want.0).abs() < 0.01 && (f64::from(p.z) - want.1).abs() < 0.01
        })
        .expect("the dead end's node");
    t.edit(|l| {
        let (x, z) = town_point(44.0, degrees(9));
        let longer = new_node(l, x, z);
        l.road(end, longer);
    });
    // two radial streets drawn on out of the town, and a bridge between their ends
    let (mut b5, mut b6) = (0, 0);
    t.edit(|l| {
        let (x, z) = town_point(410.0, degrees(5));
        b5 = new_node(l, x, z);
        let (x, z) = town_point(410.0, degrees(6));
        b6 = new_node(l, x, z);
        l.road(at(3, 5), b5);
        l.road(at(3, 6), b6);
    });
    t.edit(|l| {
        l.road_with(b5, b6, |edge| edge.class = EdgeClass::Bridge);
    });
    // two stubs out of the town, then their ends joined: large land becomes a closed block
    let (mut p, mut q) = (0, 0);
    t.edit(|l| {
        let (x, z) = town_point(430.0, degrees(8));
        p = new_node(l, x, z);
        let (x, z) = town_point(430.0, degrees(9));
        q = new_node(l, x, z);
        l.road(at(3, 8), p);
        l.road(at(3, 9), q);
    });
    t.edit(|l| {
        l.road(p, q);
    });
    // a road out of the town across the cell line `x = 512`
    t.edit(|l| {
        let (x, z) = town_point(640.0, degrees(0));
        let far = new_node(l, x, z);
        l.road(at(3, 0), far);
    });
    // a roundabout in place of a junction of the second ring
    t.edit(|l| roundabout(l, at(1, 6)));
}

type Edits = fn(&mut Town);

// The three starting layouts with their worlds and their lists of edits.
fn towns() -> [(&'static str, Layout, WorldFrame, Edits); 3] {
    [
        (
            "four streets",
            super::closed::four_streets(),
            world(),
            four_streets_edits,
        ),
        (
            "a grid town",
            grid_town(false),
            positive_world(),
            grid_town_edits,
        ),
        ("a town with bends", bends_town(), world(), bends_town_edits),
    ]
}

// B4-2: after each edit of the list, on each layout, the store is blocks from nothing. B4-3:
// an update with nothing noted does nothing.
#[test]
fn the_store_equals_blocks_from_nothing_after_every_edit() {
    for (name, layout, world, edits) in towns() {
        let mut town = Town::of(layout, world, true);
        edits(&mut town);
        assert!(town.edits >= 12, "{name}");
        let before = town.store.counters();
        let idle = town.store.update(&town.l.graph, &town.roadbed);
        assert_eq!(idle, StoreCounters::default(), "{name}");
        assert_eq!(town.store.counters(), before, "{name}");
    }
}

// B4-5: the same edits adopted one by one or in one batch, on one worker or on eight, give the
// same store.
#[test]
fn the_store_does_not_depend_on_batches_or_workers() {
    for (name, _, _, _) in towns() {
        let run = |one_by_one: bool, workers: usize| {
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(workers)
                .build()
                .expect("a worker pool");
            pool.install(|| {
                let (_, layout, world, edits) = (towns().into_iter())
                    .find(|town| town.0 == name)
                    .expect("the town");
                let mut town = Town::of(layout, world, one_by_one);
                edits(&mut town);
                town.check();
                (town.store.road_blocks(), town.store.state())
            })
        };
        let want = run(true, 1);
        for (one_by_one, workers) in [(false, 1), (true, 8), (false, 8)] {
            assert!(run(one_by_one, workers) == want, "{name}");
        }
    }
}

// Land whose chains do not link: a bridge that leaves a junction of the town's outer ring 15
// degrees beside the ring's street. The roadbed's chains share corners there, the pure
// function reports defects, and the store holds the pure function's result whole until the
// chains link again; then it follows edits by their parts as before.
#[test]
fn the_store_is_the_pure_function_while_the_chains_do_not_link() {
    let mut town = Town::of(bends_town(), world(), true);
    town.regular = false;
    let at = |radial: u32| 1 + 3 * 12 + radial;
    town.edit(|l| {
        l.road_with(at(5), at(6), |edge| edge.class = EdgeClass::Bridge);
    });
    assert!(town.store.irregular().is_some());
    assert!(!town.store.road_blocks().defects.is_empty());
    // an edit elsewhere while it lasts: everything is made again, and is right
    town.edit(|l| {
        split_between(l, 1, 2);
    });
    assert!(town.store.irregular().is_some());
    // both undone: the chains link, and the next edit is followed by its parts
    town.undo();
    town.undo();
    assert_eq!(town.store.irregular(), None);
    assert_eq!(town.store.road_blocks().defects, []);
    let rebuilds = town.store.counters().full_rebuilds;
    town.edit(|l| {
        split_between(l, 2, 3);
    });
    assert_eq!(town.store.counters().full_rebuilds, rebuilds);
}

// The cause of that defect at its smallest (round B4b): two streets 18 m apart, joined by a
// bridge square to both. A junction's mouth on an arm may take half of the arm's edge, and
// here both take it: the two mouths are one row, and the bridge has no span (the roadbed's
// `build_span_piece` gives none where the mouths leave no length between them). Yet each
// junction's piece closes its outline across its bridge mouth with a wall run. The two runs
// are that one row walked both ways, so at each end of the row two chains begin and two end.
// Returns the layout and the bridge's edge.
fn short_bridge(length: f32) -> (Layout, usize) {
    let mut l = Layout::new();
    l.node(0, 0.0, 0.0);
    l.node(1, length, 0.0);
    for (id, x, z) in [
        (2, 0.0, -80.0),
        (3, 0.0, 80.0),
        (4, length, -80.0),
        (5, length, 80.0),
    ] {
        l.node(id, x, z);
    }
    for (a, b) in [(0, 2), (0, 3), (1, 4), (1, 5)] {
        l.road(a, b);
    }
    let bridge = l.road_with(0, 1, |edge| edge.class = EdgeClass::Bridge);
    (l, bridge)
}

// Whether the two mouths of `bridge` meet: it has no span, and the node pieces at its two ends
// each carry one wall run, the one the other's reversed, corner for corner by their bits.
fn mouths_meet(l: &mut Layout, bridge: usize) -> bool {
    finalize(&mut l.graph);
    let roadbed = compiled(&l.graph);
    let runs = |node: u32| -> Vec<[[u64; 2]; 2]> {
        let mesh = roadbed.node_piece(node).expect("a node piece").mesh();
        let corner = |vertex: u32| {
            let p = mesh.positions()[vertex as usize];
            [p.x.to_bits(), p.z.to_bits()]
        };
        (mesh.wall_runs().iter())
            .map(|run| [0, run.vertices().len() - 1].map(|i| corner(run.vertices()[i])))
            .collect()
    };
    let edge = l.graph.edge(bridge);
    let (a, b) = (runs(edge.start_node), runs(edge.end_node));
    roadbed.piece_mesh(PieceId::Span(bridge)).is_none()
        && a.len() == 1
        && b.len() == 1
        && a[0] == [b[0][1], b[0][0]]
}

// The finding as it stands, pinned: the roadbed's two wall runs on one row, and what the block
// maker makes of them. The bridge of round B4 (15 degrees beside the outer ring's street at
// both of its junctions, so each mouth is pushed out to the bridge's middle) is the same case.
// When the roadbed is mended this test changes and the ignored one below passes.
#[test]
fn a_bridge_whose_two_mouths_meet_gives_two_wall_runs_on_one_row() {
    let (mut l, bridge) = short_bridge(18.0);
    assert!(mouths_meet(&mut l, bridge));
    let blocks = l.blocks();
    assert_eq!(blocks.blocks.len(), 0);
    assert!(!blocks.defects.is_empty());
    assert!(
        causes(&blocks)
            .iter()
            .all(|cause| *cause == DefectCause::CornerSharedByChains)
    );

    let mut town = bends_town();
    let bridge = town.road_with(1 + 36 + 5, 1 + 36 + 6, |edge| {
        edge.class = EdgeClass::Bridge
    });
    assert!(mouths_meet(&mut town, bridge));

    // six metres longer the bridge has a span, each wall run meets it, and the chains link
    let (mut l, bridge) = short_bridge(24.0);
    assert!(!mouths_meet(&mut l, bridge));
    let blocks = l.blocks();
    assert_eq!((blocks.blocks.len(), causes(&blocks)), (6, vec![]));
}

// What is wanted of the same layout: chains that link. They do not until the roadbed leaves
// out the wall runs of a structure that has no span (section 3.14, open).
#[test]
#[ignore = "shows an open defect of the roadbed: a bridge whose two mouths meet"]
fn a_bridge_whose_two_mouths_meet_links() {
    let (mut l, _) = short_bridge(18.0);
    assert_eq!(causes(&l.blocks()), []);
}

// Round B4 saw a street side that ends neither at a node nor on a cell line once, after that
// bridge was deleted from the graph's records. It cannot be made again (round B4b): deleted by
// the fixture's edit (the record flagged, every node laid out again) or by the calls the game's
// bulldoze makes on the graph, in its order and on its sets of nodes, the graph is the town's
// own, record for record, and so are its blocks.
#[test]
fn a_bridge_deleted_from_the_records_leaves_the_towns_graph_and_blocks() {
    use std::collections::HashSet;
    let mut town = bends_town();
    let want = town.blocks();
    assert_eq!((want.blocks.len(), causes(&want)), (42, vec![]));
    let mut with_bridge = bends_town();
    let bridge = with_bridge.road_with(1 + 36 + 5, 1 + 36 + 6, |edge| {
        edge.class = EdgeClass::Bridge
    });
    finalize(&mut with_bridge.graph);

    let mut fixture = with_bridge.graph.clone();
    fixture.delete_edge_locally(bridge);
    finalize(&mut fixture);

    // `SimulationCore::bulldoze_road_edge`: the record flagged, the adjacency rebuilt, the
    // clips of the two ends and their neighbours, the profiles of the two ends
    let mut game = with_bridge.graph.clone();
    let record = game.edge(bridge).clone();
    let ends: HashSet<u32> = [record.start_node, record.end_node].into_iter().collect();
    let mut affected = ends.clone();
    for &node in &ends {
        for &arm in game.node_adjacency(node) {
            let arm = game.edge(arm);
            affected.extend([arm.start_node, arm.end_node].map(|n| game.get_valid_node(n)));
        }
    }
    game.remove_from_spatial_index(bridge);
    game.edge_mut(bridge).deleted = true;
    game.rebuild_adjacency_list();
    game.reset_stale_lane_transitions(ends.iter().copied());
    game.rebuild_intersection_clips_for_nodes(&affected);
    game.finalize_junction_endpoint_profiles(&ends, None, &mut HashSet::new());

    for graph in [fixture, game] {
        for edge in 0..town.graph.edge_count() {
            let (was, now) = (town.graph.edge(edge), graph.edge(edge));
            assert!(
                was.deleted == now.deleted
                    && was.geometry == now.geometry
                    && was.physical_geometry == now.physical_geometry
                    && was.start_clip == now.start_clip
                    && was.end_clip == now.end_clip,
                "edge {edge}"
            );
        }
        assert!(graph.edge(bridge).deleted);
        let roadbed = compiled(&graph);
        let got = blocks_from_roads(&graph, &roadbed, &world());
        assert!(got == want);
    }
}

// A grid of `columns` by `rows` blocks of 100 m by 80 m, its south-west corner at (150, 150).
// Node `column + (columns + 1) row` stands at `(150 + 100 column, 150 + 80 row)`.
fn grid(columns: u32, rows: u32) -> Layout {
    let (mut nodes, mut roads) = (Vec::new(), Vec::new());
    for row in 0..=rows {
        for column in 0..=columns {
            let id = column + (columns + 1) * row;
            nodes.push((id, 150.0 + 100.0 * column as f32, 150.0 + 80.0 * row as f32));
            if column < columns {
                roads.push((id, id + 1));
            }
            if row < rows {
                roads.push((id, id + columns + 1));
            }
        }
    }
    layout_of(&nodes, &roads, false)
}

// B4-4 on a grid: one street through a block inside the town costs the same loops, vertices,
// closed blocks and cells whether the town is 4, 8 or 16 blocks long; no cell of large land is
// made.
#[test]
fn a_street_through_a_block_costs_the_same_in_a_larger_town() {
    let world = WorldFrame::new((0.0, 0.0), (8192.0, 4096.0));
    let through = |columns: u32, row: u32| {
        let mut town = Town::of(grid(columns, 3), world, false);
        let node = |column: u32, row: u32| column + (columns + 1) * row;
        town.edit(|l| {
            let south = split_between(l, node(1, row), node(2, row));
            let north = split_between(l, node(1, row + 1), node(2, row + 1));
            l.road(south, north);
        });
        town.check()
    };
    let inside = through(4, 1);
    assert_eq!((inside.full_rebuilds, inside.cells_made), (0, 0));
    // The block's ring goes and the two new rings come; the blocks across the two split
    // streets are traced again, since each has a new junction on its curb (their blocks come
    // out the same). The pieces read are the roadbed's rebuilt owners and the nodes at the
    // far ends of its rebuilt spans; those whose chains did not change cost the read alone.
    let want = StoreCounters {
        updates: 1,
        pieces_read: 29,
        pieces_changed: 7,
        loops_traced: 4,
        vertices_traced: 684,
        loops_thinned: 4,
        closed_made: 4,
        ..StoreCounters::default()
    };
    assert_eq!(inside, want);
    assert_eq!(through(8, 1), inside);
    assert_eq!(through(16, 1), inside);
}

// B4b-4: large land follows the edit. Three edits on the south edge of a grid town, where the
// loop round the whole town runs: a street through a block of the edge, a street out of the
// town into open land, and that street lengthened. Each costs the same pieces, walks, chain
// vertices, curbs and cells whether the town is 8, 16 or 32 blocks long (800, 1,600 and
// 3,200 m): a walk along the town's edge stops where it has spanned 512 m, and only the cells
// within reach of a curb edge that changed are made again.
#[test]
fn an_edit_on_a_towns_edge_costs_the_same_in_a_longer_town() {
    let world = WorldFrame::new((0.0, 0.0), (8192.0, 4096.0));
    let counts = |columns: u32| {
        let mut town = Town::of(grid(columns, 3), world, false);
        let node = |column: u32, row: u32| column + (columns + 1) * row;
        let mut south = 0;
        town.edit(|l| {
            south = split_between(l, node(1, 0), node(2, 0));
            let north = split_between(l, node(1, 1), node(2, 1));
            l.road(south, north);
        });
        let through = town.check();
        let mut end = 0;
        town.edit(|l| {
            end = new_node(l, 300.0, 90.0);
            l.road(south, end);
        });
        let out = town.check();
        town.edit(|l| {
            let longer = new_node(l, 300.0, 40.0);
            l.road(end, longer);
        });
        let longer = town.check();
        [through, out, longer]
    };
    // The street through the block: its two halves' rings and the two blocks across the
    // split inner street, and one walk along the town's edge that stops after 512 m. The
    // edge's curb comes out as it was but for the nodes its sections name, so the cell and
    // the cell east of it, within reach of that edge, are made again. The street out of the
    // town changes the curb of the one cell it stands in.
    let want = [
        StoreCounters {
            updates: 1,
            pieces_read: 25,
            pieces_changed: 8,
            loops_traced: 5,
            vertices_traced: 909,
            loops_thinned: 4,
            closed_made: 4,
            curbs_made: 1,
            cells_made: 2,
            ..StoreCounters::default()
        },
        StoreCounters {
            updates: 1,
            pieces_read: 19,
            pieces_changed: 5,
            loops_traced: 3,
            vertices_traced: 625,
            loops_thinned: 2,
            closed_made: 2,
            curbs_made: 1,
            cells_made: 2,
            ..StoreCounters::default()
        },
        StoreCounters {
            updates: 1,
            pieces_read: 5,
            pieces_changed: 4,
            loops_traced: 1,
            vertices_traced: 308,
            curbs_made: 1,
            cells_made: 1,
            ..StoreCounters::default()
        },
    ];
    assert_eq!(counts(8), want);
    assert_eq!(counts(16), want);
    assert_eq!(counts(32), want);
}

// The benchmark city's road graph with its far half removed (`scale` 0), as it is (1) or
// doubled (2): the copy stands `shift` metres east of the city.
fn city_variant(city: &RegionGraph, scale: u32, shift: f32) -> RegionGraph {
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
                let far = |p: &godot::prelude::Vector3| p.x > middle;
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

// A street from the middle of `edge` square across the land on its left to the next road:
// both roads split, the new street between the two new nodes. `None` when no road lies between
// 30 m and 300 m away, or the crossing is too near that road's end.
fn street_across(l: &mut Layout, edge: usize) -> Option<()> {
    let graph = &l.graph;
    let geometry = &graph.edge(edge).geometry;
    let segment = (geometry.len() - 1) / 2;
    let (a, b) = (geometry[segment], geometry[segment + 1]);
    let from = (a + b) / 2.0;
    let (dx, dz) = (f64::from(b.x - a.x), f64::from(b.z - a.z));
    let length = dx.hypot(dz);
    let (nx, nz) = (-dz / length, dx / length);
    // the nearest crossing of the ray with another road: its distance, edge, segment, point
    let mut hit: Option<(f64, usize, usize)> = None;
    for other in 0..graph.edge_count() {
        let e = graph.edge(other);
        if other == edge || e.deleted || e.primary_type != TransitType::Road {
            continue;
        }
        for (index, pair) in e.geometry.windows(2).enumerate() {
            let (px, pz) = (f64::from(pair[0].x - from.x), f64::from(pair[0].z - from.z));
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
    let near = split(l, edge, segment);
    let far = split(l, other, index);
    let (pa, pb) = (l.graph.node(near).pos, l.graph.node(far).pos);
    let mut street = l.graph.edge(edge).clone();
    street.start_node = near;
    street.end_node = far;
    street.geometry = vec![pa, pb];
    street.physical_geometry = vec![pa, pb];
    street.pocket = None;
    l.graph.add_edge(street);
    Some(())
}

// The store's counts for one street drawn from `edge` across a block of `city`, in the graph
// with its far half removed (`scale` 0), as it is (1) or doubled (2), with the count of blocks
// before the edit. `None` where the edge is gone, the street cannot be drawn, or the block does
// not lie inside the town: no closed block is added, or a cell of large land is made.
fn street_counts(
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
    town.edit(|l| drawn = street_across(l, edge));
    drawn?;
    let did = town.check();
    let inside = town.closed() == closed + 1 && did.cells_made == 0;
    if !inside {
        // a record's candidate that is not inside the town: said, and the next one is tried
        let now = town.closed();
        eprintln!(
            "PARCEL06_STORE_LOCAL_SKIP edge {edge} scale {scale}: {closed} -> {now}, {did:?}"
        );
    }
    inside.then_some((did, blocks))
}

// Round B4b: the curb beside a world cell line. A grid town 800 m long lies across the line
// `x = 512`. A street through a block of its south edge 12 m from the line, a street out of
// the town that crosses the line askew, that street lengthened, and the first street
// bulldozed: after each the store is blocks from nothing, with the curb of both cells cut at
// the line.
#[test]
fn the_store_follows_edits_beside_a_cell_line() {
    let world = WorldFrame::new((0.0, 0.0), (8192.0, 4096.0));
    let mut town = Town::of(grid(8, 3), world, true);
    let node = |column: u32, row: u32| column + 9 * row;
    let (mut south, mut end) = (0, 0);
    town.edit(|l| {
        south = split_between(l, node(3, 0), node(4, 0));
        let north = split_between(l, node(3, 1), node(4, 1));
        l.road(south, north);
    });
    let through = t_edge(&town, south);
    town.edit(|l| {
        end = new_node(l, 560.0, 70.0);
        l.road(south, end);
    });
    town.edit(|l| {
        let longer = new_node(l, 590.0, 30.0);
        l.road(end, longer);
    });
    town.edit(|l| l.graph.delete_edge_locally(through));
    assert_eq!(town.edits, 4);
    assert_eq!(town.store.counters().full_rebuilds, 1);
}

// The road that leaves node `from` northwards (towards greater z).
fn t_edge(town: &Town, from: u32) -> usize {
    let graph = &town.l.graph;
    (graph.node_adjacency(from).iter().copied())
        .find(|&edge| {
            let e = graph.edge(edge);
            let other = if e.start_node == from {
                e.end_node
            } else {
                e.start_node
            };
            !e.deleted && graph.node(other).pos.z > graph.node(from).pos.z + 1.0
        })
        .expect("the street through the block")
}

// A street of 80 m out of the town's west edge into open land, from the middle of `edge`: the
// road is split and the new street runs west from the new node. `None` when the road does not
// run north and south.
fn street_out(l: &mut Layout, edge: usize) -> Option<()> {
    let geometry = &l.graph.edge(edge).geometry;
    let segment = (geometry.len() - 1) / 2;
    let (a, b) = (geometry[segment], geometry[segment + 1]);
    if (a.x - b.x).abs() > 0.1 * (a.z - b.z).abs() {
        return None;
    }
    let near = split(l, edge, segment);
    let pa = l.graph.node(near).pos;
    let mut pb = pa;
    pb.x -= 80.0;
    let far = l.graph.add_node(pb, NodeType::Junction);
    let mut street = l.graph.edge(edge).clone();
    street.start_node = near;
    street.end_node = far;
    street.geometry = vec![pa, pb];
    street.physical_geometry = vec![pa, pb];
    street.pocket = None;
    l.graph.add_edge(street);
    Some(())
}

// The store's counts for a street drawn out of `city` from `edge` on its west edge, in the
// graph with its far half removed (`scale` 0), as it is (1) or doubled (2). `None` where the
// street cannot be drawn or makes no cell of large land again (it is not on the edge).
fn edge_counts(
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
    town.edit(|l| drawn = street_out(l, edge));
    drawn?;
    let did = town.check();
    (did.cells_made > 0 && did.full_rebuilds == 0).then_some(did)
}

// B4-4 with the helpers of the city's record, on a grid of 8 by 5 blocks: the same street
// costs the same counts with the far half of the grid removed and with the grid doubled.
#[test]
fn a_street_through_a_block_costs_the_same_in_half_and_in_twice_the_town() {
    let mut l = grid(8, 5);
    finalize(&mut l.graph);
    let world = WorldFrame::new((0.0, 0.0), (8192.0, 4096.0));
    // the street between the nodes (2, 2) and (3, 2); the copy stands 2,048 m east
    let edge = edge_between(&l, 2 + 9 * 2, 3 + 9 * 2);
    let counts = |scale: u32| street_counts(&l.graph, world, edge, scale, 2048.0);
    let (whole, blocks) = counts(1).expect("a block inside the town");
    assert_eq!(blocks, 40 + 4);
    assert_eq!(
        (whole.loops_traced, whole.closed_made, whole.pieces_changed),
        (4, 4, 7)
    );
    assert_eq!(counts(0).map(|c| c.0), Some(whole));
    assert_eq!(counts(2), Some((whole, 2 * blocks)));
}

// B4-4 on the benchmark city: one street through one block, with the city's far half removed,
// as it is, and doubled.
#[test]
#[ignore = "builds the 30k benchmark city; run once in release under the run lock"]
fn a_street_through_a_block_of_the_benchmark_city_is_local() {
    let (core, _) = PopulatedCity::build(30_000).into_core();
    let city = &core.region_graph;
    let frame = WorldFrame::of_world(&core.config);
    // a world wide enough for the copy, on the same cell lines
    let width = frame.far[0] - frame.origin[0];
    let shift = ((width / 512_000 + 2) * 512) as f32;
    let world = WorldFrame {
        origin: frame.origin,
        far: [frame.far[0] + (shift as i64) * 1000, frame.far[1]],
    };
    // The roads nearest the middle of the half of the city that every size keeps, nearest
    // first: the first whose street lies inside the city in every size.
    let live = |edge: &usize| city.get_edge(*edge).is_some_and(|e| !e.deleted);
    let first = |edge: usize| city.edge(edge).geometry[0];
    let edges: Vec<usize> = (0..city.edge_count()).filter(live).collect();
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for &edge in &edges {
        let p = first(edge);
        lo = [lo[0].min(p.x), lo[1].min(p.z)];
        hi = [hi[0].max(p.x), hi[1].max(p.z)];
    }
    let middle = [lo[0] + (hi[0] - lo[0]) / 4.0, (lo[1] + hi[1]) / 2.0];
    let mut nearest = edges.clone();
    nearest.sort_by(|&a, &b| {
        let far = |edge: usize| {
            let p = first(edge);
            (p.x - middle[0]).hypot(p.z - middle[1])
        };
        far(a).total_cmp(&far(b)).then(a.cmp(&b))
    });
    let found = nearest.into_iter().take(24).find_map(|edge| {
        let whole = street_counts(city, world, edge, 1, shift)?;
        let half = street_counts(city, world, edge, 0, shift)?;
        let double = street_counts(city, world, edge, 2, shift)?;
        Some((edge, half, whole, double))
    });
    let (edge, half, whole, double) = found.expect("a block inside the city");
    for (name, (did, blocks)) in [("half", half), ("whole", whole), ("double", double)] {
        eprintln!("PARCEL06_STORE_LOCAL {name}: edge {edge}, {blocks} blocks before, {did:?}");
    }
    assert_eq!(half.0, whole.0);
    assert_eq!(double.0, whole.0);
}

// B4b-4 on the benchmark city: one street out of the city's west edge into open land, with the
// city's far half removed, as it is, and doubled.
#[test]
#[ignore = "builds the 30k benchmark city; run once in release under the run lock"]
fn a_street_out_of_the_benchmark_citys_edge_is_local() {
    let (core, _) = PopulatedCity::build(30_000).into_core();
    let city = &core.region_graph;
    let frame = WorldFrame::of_world(&core.config);
    // a world wide enough for the copy, on the same cell lines
    let width = frame.far[0] - frame.origin[0];
    let shift = ((width / 512_000 + 2) * 512) as f32;
    let world = WorldFrame {
        origin: frame.origin,
        far: [frame.far[0] + (shift as i64) * 1000, frame.far[1]],
    };
    // the city's roads from the west, the westmost first: the first that runs north and
    // south on the city's edge
    let live = |edge: &usize| city.get_edge(*edge).is_some_and(|e| !e.deleted);
    let west = |edge: usize| {
        let geometry = &city.edge(edge).geometry;
        geometry.iter().map(|p| p.x).fold(f32::MIN, f32::max)
    };
    let mut edges: Vec<usize> = (0..city.edge_count()).filter(live).collect();
    edges.sort_by(|&a, &b| west(a).total_cmp(&west(b)).then(a.cmp(&b)));
    let found = edges.into_iter().take(48).find_map(|edge| {
        let whole = edge_counts(city, world, edge, 1, shift)?;
        let half = edge_counts(city, world, edge, 0, shift)?;
        let double = edge_counts(city, world, edge, 2, shift)?;
        Some((edge, half, whole, double))
    });
    let (edge, half, whole, double) = found.expect("a road on the city's west edge");
    for (name, did) in [("half", half), ("whole", whole), ("double", double)] {
        eprintln!("PARCEL06_STORE_EDGE {name}: edge {edge}, {did:?}");
    }
    assert_eq!(half, whole);
    assert_eq!(double, whole);
}
