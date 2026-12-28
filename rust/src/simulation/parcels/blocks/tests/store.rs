// SPDX-License-Identifier: GPL-3.0-or-later

//! The block store against blocks from nothing (`docs/parcels.md` section 3.15, row B4).
//!
//! A [`Town`] is a road graph with its roadbed and a store. Every edit goes the way a road
//! commit goes: the graph's records change, the roadbed compiles the pieces of the changed
//! records and installs them, and the store is told the owners the roadbed rebuilt. After each
//! edit the store's blocks must be the pure function's on the edited graph, whole: outlines,
//! kinds, sides, keys and defects.

use super::super::super::geom::{Place, point_in_polygon};
use super::super::bench::{CityStreet, city_variant, commit_roads, split, wide_world};
use super::super::store::{BlockStore, StoreCounters};
use super::holes_fixtures::{grid_town, layout_of, positive_world};
use super::split_fixtures::{bends_town, town_point};
use super::*;
use crate::simulation::network::roadbed::{PieceId, RoadbedRestore};
use crate::simulation::network::roundabouts::{
    RoundaboutLayout, RoundaboutRequest, RoundaboutSite, default_diameter_m,
};
use crate::simulation::network::types::EdgeClass;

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
    // their pieces as a commit does (`bench::commit_roads`, which the benchmark shares). The
    // store is told what the roadbed rebuilt.
    fn edit(&mut self, change: impl FnOnce(&mut Layout)) {
        let before = self.l.graph.clone();
        change(&mut self.l);
        finalize(&mut self.l.graph);
        let restore = commit_roads(&before, &self.l.graph, &mut self.roadbed);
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

// Splits the road between `a` and `b` at the middle of its line.
fn split_between(l: &mut Layout, a: u32, b: u32) -> u32 {
    let edge = edge_between(l, a, b);
    let segment = (l.graph.edge(edge).geometry.len() - 1) / 2;
    split(&mut l.graph, edge, segment)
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
            crate::simulation::parcels::blocks::tests::closed_fixtures::four_streets(),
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
        let got = blocks_with_large_land(&graph, &roadbed, &world());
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
    assert_eq!((inside.full_rebuilds, inside.cells_marked), (0, 0));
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
    // town changes the curb of the one cell it stands in. Since round U4 no block of large land
    // is made: the cells within reach of a changed curb edge are marked for the book's zoned
    // land (`cells_marked`), those with no curb of their own (open land south of the town)
    // included, where the cells made counted only cells whose land gave a block.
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
            cells_marked: 2,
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
            cells_marked: 4,
            ..StoreCounters::default()
        },
        StoreCounters {
            updates: 1,
            pieces_read: 5,
            pieces_changed: 4,
            loops_traced: 1,
            vertices_traced: 308,
            curbs_made: 1,
            cells_marked: 2,
            ..StoreCounters::default()
        },
    ];
    assert_eq!(counts(8), want);
    assert_eq!(counts(16), want);
    assert_eq!(counts(32), want);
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

    // Round C1: a street that runs along the line x = 512, 13 m east of it with its west curb,
    // north of the town and across the line z = 512 too. Its west land reaches 60.5 m across
    // the line. It is drawn, drawn on, a second street is drawn 22 m west of the line within
    // reach of the same land, and the first is bulldozed.
    // large land as the store made it before round U4 (the store holds closed blocks and the
    // curb, checked against blocks from nothing after every edit)
    let in_a_block = |town: &Town, p: Point| {
        (blocks_with_large_land(&town.l.graph, &town.roadbed, &town.world).blocks.iter())
            .any(|b| point_in_polygon(&world_outline(b), p) == Place::Inside)
    };
    let (mut first, mut second) = (0, 0);
    town.edit(|l| {
        let (a, b) = (new_node(l, 530.0, 470.0), new_node(l, 530.0, 560.0));
        first = l.road(a, b);
        let c = new_node(l, 530.0, 640.0);
        second = l.road(b, c);
    });
    assert!(in_a_block(&town, [470_000, 500_000]));
    town.edit(|l| {
        let end = l.graph.edge(second).end_node;
        let c = new_node(l, 530.0, 700.0);
        l.road(end, c);
    });
    town.edit(|l| {
        let (d, e) = (new_node(l, 490.0, 470.0), new_node(l, 490.0, 700.0));
        l.road(d, e);
    });
    assert!(in_a_block(&town, [470_000, 500_000]));
    town.edit(|l| {
        l.graph.delete_edge_locally(first);
        l.graph.delete_edge_locally(second);
    });
    assert_eq!(town.edits, 8);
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
    town.edit(|l| drawn = CityStreet::Out.draw(&mut l.graph, edge));
    drawn?;
    let did = town.check();
    (did.cells_marked > 0 && did.full_rebuilds == 0).then_some(did)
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
    // the closed blocks only: the store makes no block of large land since round U4
    assert_eq!(blocks, 40);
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
    let roads = crate::nodes::sim::city_roads::build_city_roads(30_000);
    let city = &roads.graph;
    // a world wide enough for the copy, on the same cell lines
    let (world, shift) = wide_world(roads.world);
    // The roads nearest the middle of the half of the city that every size keeps, nearest
    // first: the first whose street lies inside the city in every size.
    let nearest = CityStreet::Through.candidates(city);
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
    let roads = crate::nodes::sim::city_roads::build_city_roads(30_000);
    let city = &roads.graph;
    // a world wide enough for the copy, on the same cell lines
    let (world, shift) = wide_world(roads.world);
    // the city's roads from the west, the westmost first: the first that runs north and
    // south on the city's edge
    let edges = CityStreet::Out.candidates(city);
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

// Round CL2 (`PARCEL-37`): a junction drawn and bulldozed 61 m from a cell line, west of the line
// `x = 512` and east of it on a street that crosses it, and one 61 m from both lines of the
// corner of four cells at (1024, 1024) on a street that crosses the line askew. After each edit
// the store is blocks from nothing, whole; each corner's land across the line is in a block of
// the corner's cell while the junction stands.
#[test]
fn the_store_follows_a_street_corner_drawn_and_bulldozed_beside_a_cell_line() {
    let world = WorldFrame::new((0.0, 0.0), (2048.0, 2048.0));
    let mut l = Layout::new();
    // the street along z = 400 across x = 512, with nodes 61 m each side of the line
    l.node(0, 200.0, 400.0);
    l.node(1, 451.0, 400.0);
    l.node(2, 573.0, 400.0);
    l.node(3, 800.0, 400.0);
    l.road(0, 1);
    l.road(1, 2);
    l.road(2, 3);
    // the street across the line x = 1024, askew, with a node 61 m from both lines
    l.node(4, 800.0, 955.0);
    l.node(5, 963.0, 963.0);
    l.node(6, 1200.0, 975.0);
    l.road(4, 5);
    l.road(5, 6);
    let mut town = Town::of(l, world, true);
    // large land as the store made it before round U4 (the store holds closed blocks and the
    // curb, checked against blocks from nothing after every edit)
    let held = |town: &Town, p: Point| {
        (blocks_with_large_land(&town.l.graph, &town.roadbed, &town.world).blocks.iter())
            .find(|b| point_in_polygon(&world_outline(b), p) == Place::Inside)
            .map(|b| b.land)
    };
    let cell = |x, z| Some(BlockLand::Large { cell: (x, z) });
    for (node, x, beside) in [(1, 451.0, [514_000, 420_000]), (2, 573.0, [510_000, 420_000])] {
        let mut arms = Vec::new();
        town.edit(|l| {
            let (a, b) = (new_node(l, x, 300.0), new_node(l, x, 520.0));
            arms = vec![l.road(a, node), l.road(node, b)];
        });
        // the corner's land across the line: the cell of the junction's
        let corner = if node == 1 { cell(0, 0) } else { cell(1, 0) };
        assert_eq!(held(&town, beside), corner);
        town.edit(|l| {
            for &arm in arms.iter().rev() {
                l.graph.delete_edge_locally(arm);
            }
        });
        // without it, the cell the land lies in
        let lies = if node == 1 { cell(1, 0) } else { cell(0, 0) };
        assert_eq!(held(&town, beside), lies);
    }
    let mut arms = Vec::new();
    town.edit(|l| {
        let (a, b) = (new_node(l, 963.0, 800.0), new_node(l, 963.0, 1200.0));
        arms = vec![l.road(a, 5), l.road(5, b)];
    });
    assert_eq!(held(&town, [1_026_000, 990_000]), cell(1, 1));
    // the north arm's corner across z = 1024 gives way: the askew street's own apron from the
    // far cell (2, 1) leans 3 m over x = 1024 into the land beyond z = 1024, another cell's
    // street reaching it, so decision 39 decides that corner: cell (1, 2)'s own north arm
    assert_eq!(held(&town, [990_000, 1_026_000]), cell(1, 2));
    town.edit(|l| {
        for &arm in arms.iter().rev() {
            l.graph.delete_edge_locally(arm);
        }
    });
    assert_eq!(town.edits, 6);
}
