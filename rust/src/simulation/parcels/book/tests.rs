// SPDX-License-Identifier: GPL-3.0-or-later

//! The book's free-parcel cache (`PARCEL-06` round W2, `docs/parcels.md` sections 19.4 and
//! 19.14): against cuts from nothing after mixed lists of road edits made through the game's
//! own paths, paint gestures through the paint session and built parcels added and released
//! (bar W2-1); its cost by counters in towns of three lengths (W2-2); the same cache whatever
//! the adoptions and the workers (W2-6); and the release record on the benchmark city (W2-5).

use super::free::{FreeBlock, check_free};
use super::*;
use crate::nodes::sim::core::{CityTreasury, RoadCommitRequest, SimCore};
use crate::simulation::core::config::WorldConfig;
use crate::simulation::network::graph::{RegionGraph, RoadParking};
use crate::simulation::network::road_edit::RoadProfile;
use crate::simulation::network::road_types::RoadAttributes;
use crate::simulation::network::roadbed::RoadbedSystem;
use crate::simulation::network::roadbed::fixtures::{finalize, point, road_edge};
use crate::simulation::network::types::{EdgeClass, NodeType};
use crate::simulation::parcels::blocks::bench::{commit_roads, lay_out, split};
use crate::simulation::parcels::blocks::{RoadBlock, blocks_from_roads};
use crate::simulation::parcels::check::check_parcels;
use crate::simulation::parcels::joined::PlotRequest;
use crate::simulation::parcels::paint::{
    Paint, PaintCounts, PaintSession, PaintTool, RoadbedLand, ScanScratch, fill_changes,
};
use crate::simulation::parcels::slab_check;
use crate::simulation::parcels::types::Block;
use godot::prelude::Vector3;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------------------------
// The game's own paths.

// The game's core on a flat world of 1,024 m with a grid of 3 by 3 blocks of 100 m, its roads
// committed one by one through the road tool's commit, and every job adopted.
pub(crate) fn grid_city() -> SimCore {
    let mut core = SimCore {
        treasury: CityTreasury::new(1.0e9),
        ..SimCore::new(WorldConfig::new(1024.0, 1024.0, 40.0, 10.0))
    };
    core.benchmark_mode = false;
    core.precompute_road_mesh_data();
    let lines = [-150.0, -50.0, 50.0, 150.0];
    for &z in &lines {
        for pair in lines.windows(2) {
            commit(&mut core, (pair[0], z), (pair[1], z));
        }
    }
    for &x in &lines {
        for pair in lines.windows(2) {
            commit(&mut core, (x, pair[0]), (x, pair[1]));
        }
    }
    core.adopt_pending_cell_lots();
    core
}

pub(crate) fn commit(core: &mut SimCore, from: (f32, f32), to: (f32, f32)) {
    let at = |core: &SimCore, (x, z): (f32, f32)| {
        Vector3::new(x, core.heightmap.sample_height_world(x, z), z)
    };
    let points = vec![at(core, from), at(core, to)];
    let outcome = core.commit_road(
        RoadCommitRequest {
            points,
            fwd_lanes: 1,
            bkw_lanes: 1,
            snap_to_existing_roads: true,
            profile: RoadProfile::FollowGround,
            median: None,
            parking: RoadParking::NONE,
            attributes: RoadAttributes::DEFAULT,
            preview: None,
        },
        Instant::now(),
        Default::default(),
    );
    assert!(outcome.committed, "{}", outcome.rejection);
}

// The live edge between the nodes nearest `a` and `b`.
pub(crate) fn edge_between(core: &SimCore, a: (f32, f32), b: (f32, f32)) -> usize {
    let graph = &core.region_graph;
    let near = |(x, z): (f32, f32)| {
        (0..graph.node_count() as u32)
            .filter(|&n| {
                (n as usize) < graph.node_adjacency_count()
                    && graph
                        .node_adjacency(n)
                        .iter()
                        .any(|&e| !graph.edge(e).deleted)
            })
            .min_by(|&p, &q| {
                let d = |n: u32| {
                    let pos = graph.node(n).pos;
                    (pos.x - x).hypot(pos.z - z)
                };
                d(p).total_cmp(&d(q))
            })
            .expect("a live node")
    };
    let (a, b) = (near(a), near(b));
    (graph.node_adjacency(a).iter().copied())
        .find(|&id| {
            let e = graph.edge(id);
            let ends = [e.start_node, e.end_node].map(|n| graph.get_valid_node(n));
            !e.deleted && (ends == [a, b] || ends == [b, a])
        })
        .expect("a road between the nodes")
}

// The key of the block that holds the world point `(x, z)` in metres.
pub(crate) fn block_at(core: &SimCore, x: f32, z: f32) -> u64 {
    let p = [(x * 1000.0) as i64, (z * 1000.0) as i64];
    let store = core.parcels.store();
    let world = core.parcels.world();
    let mut keys = Vec::new();
    store.blocks_in_chunk(world.cell_of(p), &mut keys);
    (keys.into_iter())
        .find(|&k| {
            let b = store.block(k).unwrap();
            let local = [p[0] - b.origin[0], p[1] - b.origin[1]];
            crate::simulation::parcels::paint::holds(&b.input.outline, local)
        })
        .expect("a block holds the point")
}

// One paint gesture through the paint session on the book's raster, as the paint tool will
// make it: begun at `at` (metres) with the blocks near the press, moved through `to`,
// committed, and its changes noted.
pub(crate) fn gesture(core: &mut SimCore, tool: PaintTool, value: Paint, at: (f32, f32), to: &[(f32, f32)]) {
    core.adopt_pending_cell_lots();
    let mm = |(x, z): (f32, f32)| [(x * 1000.0) as i64, (z * 1000.0) as i64];
    let press = mm(at);
    let book = &mut core.parcels;
    let roadbed = &core.transit_network.roadbed;
    let mut session = PaintSession::new();
    let changes = {
        let store = book.store();
        let mut keys = Vec::new();
        store.blocks_in_chunk(book.world().cell_of(press), &mut keys);
        let near: Vec<&RoadBlock> = keys.iter().filter_map(|&k| store.block(k)).collect();
        let mut land = RoadbedLand::new(roadbed);
        session.begin(book.raster(), &mut land, &near, tool, value, press);
        for &p in to {
            session.move_to(book.raster(), &mut land, mm(p));
        }
        session.preview().to_vec()
    };
    session.commit(book.raster_mut());
    book.note_paint(&changes);
}

// A block fill with `value` at `(x, z)`.
pub(crate) fn fill(core: &mut SimCore, value: Paint, x: f32, z: f32) {
    gesture(core, PaintTool::Fill, value, (x, z), &[]);
}

// Adopts and compares the cache with cuts from nothing on the live roads (bar W2-1).
pub(crate) fn check(core: &mut SimCore, name: &str) {
    core.adopt_pending_cell_lots();
    assert!(core.parcels.is_current(), "{name}: the book is current");
    let book = &core.parcels;
    let blocks = blocks_from_roads(
        &core.region_graph,
        &core.transit_network.roadbed,
        book.world(),
    );
    let contents = book.contents();
    check_free(
        &contents.free,
        &blocks,
        &contents.store,
        &contents.raster,
        &contents.built,
        book.world(),
    );
}

// A built parcel from the free parcel `index` of the painted block at `(x, z)`, as a placement
// will record it: its polygon in world millimetres, the block's release count.
fn build_on(
    core: &mut SimCore,
    x: f32,
    z: f32,
    pick: impl Fn(u64, &FreeBlock) -> Vec<Point>,
) -> u64 {
    core.adopt_pending_cell_lots();
    let key = block_at(core, x, z);
    let book = &mut core.parcels;
    let entry = book.free_block(key).expect("a painted block");
    let land_use = entry.cut.land_use;
    let polygon = book.to_world(key, &pick(key, entry)).unwrap();
    let build_generation = book.built().releases(key);
    book.add_built(BuiltRecord {
        polygon,
        land_use,
        build_generation,
    })
}

// One step of the mixed list: a road edit through the game's path, a gesture, or a built
// parcel added or released.
type Step = (&'static str, fn(&mut SimCore, &mut Vec<u64>));

fn steps() -> Vec<Step> {
    vec![
        ("houses filled in the west blocks", |core, _| {
            fill(core, Paint::Land(LandUse::ResidentialLow), -100.0, -100.0);
            fill(core, Paint::Land(LandUse::ResidentialLow), -100.0, 0.0);
        }),
        ("industry filled in the middle block", |core, _| {
            fill(core, Paint::Land(LandUse::IndustrialLow), 0.0, 0.0);
        }),
        ("shops brushed over the east blocks", |core, _| {
            let brush = PaintTool::Brush { radius: 30_000 };
            let shops = Paint::Land(LandUse::CommercialLow);
            gesture(
                core,
                brush,
                shops,
                (100.0, -120.0),
                &[(100.0, -60.0), (100.0, 60.0)],
            );
        }),
        (
            "a house built on a parcel of the south-west block",
            |core, built| {
                let first = |_, e: &FreeBlock| e.free_parcels()[0].polygon.clone();
                built.push(build_on(core, -100.0, -100.0, first));
            },
        ),
        (
            "a joined plot of industry built in the middle block",
            |core, built| {
                let id = build_on(core, 0.0, 0.0, |key, e| {
                    let request = PlotRequest {
                        rect_width: 40_000,
                        rect_depth: 30_000,
                        area: 2_400_000_000,
                        key: 7,
                    };
                    let plot = super::free::plot_for(key, e, &request, LandUse::IndustrialLow);
                    plot.expect("a joined plot of industry").polygon
                });
                built.push(id);
            },
        ),
        (
            "a street through the painted south-west block",
            |core, _| {
                commit(core, (-100.0, -150.0), (-100.0, -50.0));
            },
        ),
        ("undo of that street", |core, _| {
            assert!(core.undo_action_internal());
            core.finalize_network_render_products();
        }),
        ("the street again", |core, _| {
            commit(core, (-100.0, -150.0), (-100.0, -50.0));
        }),
        ("bulldoze of the street", |core, _| {
            let edge = edge_between(core, (-100.0, -150.0), (-100.0, -50.0));
            assert!(core.bulldoze_road_edge_for_test(edge));
            core.finalize_network_render_products();
        }),
        ("no-build flag set beside the middle block", |core, _| {
            let edge = edge_between(core, (-50.0, -50.0), (50.0, -50.0));
            core.set_no_building_spawn_internal(edge as i32, true);
        }),
        (
            "a spot of shops that leaves the middle block's majority",
            |core, _| {
                let brush = PaintTool::Brush { radius: 5_000 };
                gesture(
                    core,
                    brush,
                    Paint::Land(LandUse::CommercialLow),
                    (0.0, 20.0),
                    &[],
                );
            },
        ),
        ("the middle block repainted as houses", |core, _| {
            fill(core, Paint::Land(LandUse::ResidentialLow), 0.0, 0.0);
        }),
        ("no-build flag cleared", |core, _| {
            let edge = edge_between(core, (-50.0, -50.0), (50.0, -50.0));
            core.set_no_building_spawn_internal(edge as i32, false);
        }),
        (
            "a street of the painted east blocks becomes a bridge",
            |core, _| {
                let edge = edge_between(core, (50.0, -50.0), (150.0, -50.0));
                assert!(core.set_edge_class_internal(edge as i32, 1));
                core.finalize_network_render_products();
                assert_eq!(core.region_graph.edge(edge).class, EdgeClass::Bridge);
            },
        ),
        ("the bridge a street again", |core, _| {
            let edge = edge_between(core, (50.0, -50.0), (150.0, -50.0));
            assert!(core.set_edge_class_internal(edge as i32, 0));
            core.finalize_network_render_products();
        }),
        ("the first built parcel released", |core, built| {
            core.adopt_pending_cell_lots();
            let id = built.remove(0);
            assert!(core.parcels.release_built(id).is_some());
        }),
        ("the north-west block erased", |core, _| {
            fill(core, Paint::None, -100.0, 0.0);
        }),
        ("a street out of the painted east blocks", |core, _| {
            commit(core, (150.0, 0.0), (230.0, 0.0));
        }),
        ("houses brushed across two blocks and a road", |core, _| {
            let brush = PaintTool::Brush { radius: 20_000 };
            let houses = Paint::Land(LandUse::ResidentialLow);
            gesture(core, brush, houses, (-100.0, 100.0), &[(0.0, 100.0)]);
        }),
    ]
}

// Runs the list; `adopt` is called after every step that does not adopt by itself. Returns the
// cache's entries at the end.
fn run(core: &mut SimCore, mut after: impl FnMut(&mut SimCore, &str)) -> BTreeMap<u64, FreeBlock> {
    let mut built = Vec::new();
    for (name, step) in steps() {
        step(core, &mut built);
        after(core, name);
    }
    core.adopt_pending_cell_lots();
    core.parcels.contents().free.blocks().clone()
}

// W2-1: after every step of the mixed list the cache equals cuts from nothing on the live
// roads; in debug test builds the same check also runs inside every update, job and gesture.
#[test]
fn the_cache_follows_road_edits_paint_and_built_parcels_in_the_game() {
    let mut core = grid_city();
    let mut painted = 0;
    let entries = run(&mut core, |core, name| {
        check(core, name);
        painted = painted.max(core.parcels.contents().free.blocks().len());
    });
    assert!(painted >= 5, "{painted} painted blocks at most");
    assert!(!entries.is_empty());
    // some cut held built parcels, both methods were cut, and the counts and re-reads moved
    let counters = core.parcels.free_counters();
    assert!(counters.rereads >= 1, "{counters:?}");
    assert!(counters.cuts >= 10, "{counters:?}");
    assert!(counters.dropped >= 1, "{counters:?}");
}

// W2-6: the same list adopted at once on one worker, adopted late (every job sleeps first, the
// next step's own adoption takes it) on eight, and with the road edits piled up (held, then
// read by one update) on eight gives the same cache.
#[test]
fn the_cache_does_not_depend_on_adoptions_or_workers() {
    // 0 adopted at once, 1 late, 2 piled; the three cities side by side, each on its thread
    let final_cache = |adopted: u8, workers: usize| {
        let mut core = grid_city();
        if adopted == 1 {
            core.parcels.hooks.job_delay = Some(Duration::from_millis(30));
        }
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(workers)
            .build()
            .expect("a worker pool");
        pool.install(|| {
            run(&mut core, |core, name| {
                if adopted == 0 {
                    core.adopt_pending_cell_lots();
                }
                // the road edits from the first street to its bulldoze pile up and are read
                // by one update
                if adopted == 2 && name == "a joined plot of industry built in the middle block" {
                    core.adopt_pending_cell_lots();
                    core.parcels.hooks.hold = true;
                }
                if adopted == 2 && name == "bulldoze of the street" {
                    let (graph, roadbed) = (&core.region_graph, &core.transit_network.roadbed);
                    core.parcels.let_go(graph, roadbed);
                }
            })
        })
    };
    let caches: Vec<BTreeMap<u64, FreeBlock>> = std::thread::scope(|scope| {
        let runs: Vec<_> = [(0, 1), (1, 8), (2, 8)]
            .into_iter()
            .map(|(adopted, workers)| scope.spawn(move || final_cache(adopted, workers)))
            .collect();
        runs.into_iter()
            .map(|run| run.join().expect("a run"))
            .collect()
    });
    assert!(!caches[0].is_empty());
    assert!(caches[1] == caches[0], "adopted late on eight workers");
    assert!(caches[2] == caches[0], "piled up on eight workers");
}

// ---------------------------------------------------------------------------------------------
// Towns of three lengths (W2-2).

// A row of `columns` blocks of 100 m by 80 m, its south-west corner at (-900, 100): node
// `column + (columns + 1) row` at `(-900 + 100 column, 100 + 80 row)`.
fn row_town(columns: u32) -> RegionGraph {
    let mut graph = RegionGraph::new();
    for row in 0..=1 {
        for column in 0..=columns {
            let at = point(
                -900.0 + 100.0 * column as f32,
                100.0 + 80.0 * row as f32,
                false,
            );
            graph.add_node(at, NodeType::Junction);
        }
    }
    let road = |graph: &mut RegionGraph, a: u32, b: u32| {
        let (pa, pb) = (graph.node(a).pos, graph.node(b).pos);
        let mut edge = road_edge(a, b, vec![pa, pb], 7.0);
        edge.fwd_lanes = 1;
        edge.bkw_lanes = 1;
        graph.add_edge(edge)
    };
    for row in 0..=1 {
        for column in 0..=columns {
            let id = column + (columns + 1) * row;
            if column < columns {
                road(&mut graph, id, id + 1);
            }
            if row == 0 {
                road(&mut graph, id, id + columns + 1);
            }
        }
    }
    finalize(&mut graph);
    graph
}

fn town_world() -> WorldFrame {
    WorldFrame::new((-2048.0, -2048.0), (4096.0, 4096.0))
}

// A town's book with every closed block filled with houses through the fill gesture.
fn painted_town(columns: u32) -> (RegionGraph, RoadbedSystem, ParcelBook) {
    let graph = row_town(columns);
    let mut roadbed = RoadbedSystem::new(512.0);
    roadbed.compile_dirty(&graph);
    let mut book = ParcelBook::from_roads(town_world(), &graph, &roadbed);
    let blocks: Vec<RoadBlock> = book.store().road_blocks().blocks;
    for column in 0..columns {
        let at = [(-850_000 + 100_000 * column as i64), 140_000];
        paint_at(&mut book, &blocks, at, Paint::Land(LandUse::ResidentialLow));
    }
    (graph, roadbed, book)
}

// A block fill at `at` (world millimetres), written and noted.
fn paint_at(book: &mut ParcelBook, blocks: &[RoadBlock], at: Point, value: Paint) {
    let refs: Vec<&RoadBlock> = blocks.iter().collect();
    let mut out = Vec::new();
    fill_changes(
        book.raster(),
        &refs,
        at,
        value,
        &mut ScanScratch::default(),
        &mut out,
    );
    assert!(!out.is_empty());
    for c in &out {
        book.raster_mut().set(c.texel, c.new);
    }
    book.note_paint(&out);
}

// What the cache did for one edit: the paint's counts, the cuts, the re-reads and the keys cut.
fn did(book: &ParcelBook, before: &FreeCounters, cut_from: usize) -> ([u64; 4], Vec<u64>) {
    let now = book.free_counters();
    (
        [
            now.paint.blocks_counted - before.paint.blocks_counted,
            now.paint.texels_counted - before.paint.texels_counted,
            now.cuts - before.cuts,
            now.rereads - before.rereads,
        ],
        book.cut_log()[cut_from..].to_vec(),
    )
}

// W2-2: a fill in one block counts and cuts that block and no other; a spot that leaves the
// majority counts it and reads its land uses again, cutting nothing; a street through a painted
// block cuts the painted blocks the store reports changed and no other; the same counts in a
// town twice and four times as long; with nothing changed, nothing is counted or cut.
#[test]
fn the_cache_costs_what_the_edit_touches_in_any_length_of_town() {
    let mut records = Vec::new();
    for columns in [4, 8, 16] {
        let (mut graph, mut roadbed, mut book) = painted_town(columns);
        let blocks: Vec<RoadBlock> = book.store().road_blocks().blocks;
        let key_at = |book: &ParcelBook, at: Point| {
            let store = book.store();
            let mut keys = Vec::new();
            store.blocks_in_chunk(book.world().cell_of(at), &mut keys);
            (keys.into_iter())
                .find(|&k| {
                    let b = store.block(k).unwrap();
                    let local = [at[0] - b.origin[0], at[1] - b.origin[1]];
                    crate::simulation::parcels::paint::holds(&b.input.outline, local)
                })
                .unwrap()
        };
        // the second block from the west
        let second = [-750_000, 140_000];
        let key = key_at(&book, second);

        let (before, from) = (book.free_counters(), book.cut_log().len());
        paint_at(
            &mut book,
            &blocks,
            second,
            Paint::Land(LandUse::IndustrialLow),
        );
        let fill = did(&book, &before, from);
        assert_eq!(fill.1, [key], "the fill cuts its block alone");

        let (before, from) = (book.free_counters(), book.cut_log().len());
        let t = book.raster().texel_at(second).unwrap();
        let spot = TexelChange {
            texel: t,
            old: book.raster().get(t),
            new: Paint::Land(LandUse::CommercialLow),
        };
        book.raster_mut().set(t, spot.new);
        book.note_paint(&[spot]);
        let reread = did(&book, &before, from);
        assert_eq!(reread.0[2..], [0, 1], "a spot reads the land uses again");

        // a street through the third block from the west: the town's own road edit
        let (before, from) = (book.free_counters(), book.cut_log().len());
        let was = graph.clone();
        let edge = |graph: &RegionGraph, a: u32, b: u32| {
            (0..graph.edge_count())
                .find(|&e| {
                    let r = graph.edge(e);
                    !r.deleted && r.start_node == a && r.end_node == b
                })
                .unwrap()
        };
        let south = split(&mut graph, edge(&was, 2, 3), 0);
        let north = split(&mut graph, edge(&was, 2 + columns + 1, 3 + columns + 1), 0);
        let (pa, pb) = (graph.node(south).pos, graph.node(north).pos);
        let mut street = road_edge(south, north, vec![pa, pb], 7.0);
        street.fwd_lanes = 1;
        street.bkw_lanes = 1;
        graph.add_edge(street);
        lay_out(&mut graph);
        commit_roads(&was, &graph, &mut roadbed);
        let rebuilt = roadbed.take_rebuilt_owners();
        book.note_rebuilt(&graph, &rebuilt, roadbed.generation());
        book.update_in_place(&graph, &roadbed);
        let road = did(&book, &before, from);
        // every painted block the store changed is cut, and nothing else
        let changed: Vec<u64> = book.store().changed_keys().to_vec();
        let mut want: Vec<u64> = (changed.iter().copied())
            .filter(|k| book.free_block(*k).is_some())
            .collect();
        want.sort_unstable();
        assert_eq!(
            road.1, want,
            "the street cuts the painted blocks it changed"
        );
        assert!(!want.is_empty());

        // nothing changed: nothing counted, looked at or cut
        let before = book.free_counters();
        book.note_paint(&[]);
        book.update_in_place(&graph, &roadbed);
        assert_eq!(book.free_counters(), before, "idle is free");
        records.push((fill.0, reread.0, road.0, road.1.len()));
    }
    // (blocks counted, texels counted, blocks cut, blocks read again) of the fill, the spot and
    // the street, and the blocks the street cut: its block's two halves
    let want = ([1, 1573, 1, 0], [1, 1573, 0, 1], [2, 1396, 2, 0], 2);
    assert_eq!(records[0], want);
    assert_eq!(records[1], records[0], "twice as long");
    assert_eq!(records[2], records[0], "four times as long");
}

// ---------------------------------------------------------------------------------------------
// The record on the benchmark city (W2-4, W2-5), in release.

// Both checks of the kernel on every cached cut: each root's parcels against the root, the
// whole cut's against the block. Returns the free parcels, the roots, the cuts given roots and
// the cuts with parcels outside the whole block.
pub(crate) fn check_cuts(book: &ParcelBook) -> [usize; 4] {
    let mut counts = [0; 4];
    for (key, entry) in book.contents().free.blocks() {
        let cut = &entry.cut;
        let profile = cut.land_use.profile_in_force();
        let free = cut.free as usize;
        counts[0] += free;
        counts[1] += cut.roots.len();
        for (r, root) in cut.roots.iter().enumerate() {
            let end = cut
                .roots
                .get(r + 1)
                .map_or(free, |next| next.first as usize);
            let parcels = &cut.parcels[root.first as usize..end];
            let v = check_parcels(&root.block, &profile, parcels);
            assert_eq!(v, Default::default(), "block {key:#x} root {r}");
            let polygons = parcels.iter().map(|p| &p.polygon[..]);
            let s = slab_check::check_block(root.block.outline(), polygons);
            assert!(s.is_clean(), "block {key:#x} root {r}: {s:?}");
        }
        if cut.roots.len() > 1 || cut.roots.first().is_some_and(|r| r.tree.is_some()) {
            let whole = Block::new(&book.store().block(*key).unwrap().input).unwrap();
            counts[2] += usize::from(cut.roots.len() > 1);
            let v = check_parcels(&whole, &profile, &cut.parcels);
            counts[3] += usize::from(v != Default::default());
        }
    }
    counts
}

// The heap bytes of one entry, as its vectors hold them: what the cache keeps beside the store.
fn entry_bytes(entry: &FreeBlock) -> usize {
    use std::mem::size_of;
    let polygon = |p: &Vec<Point>| p.capacity() * size_of::<Point>();
    let cut = &entry.cut;
    let mut bytes = size_of::<FreeBlock>();
    bytes += cut.parcels.capacity() * size_of::<Parcel>();
    bytes += cut
        .parcels
        .iter()
        .map(|p| polygon(&p.polygon))
        .sum::<usize>();
    bytes += cut.zoned.capacity() * size_of::<Option<LandUse>>();
    bytes += cut.centres.capacity() * size_of::<Option<crate::simulation::parcels::paint::Texel>>();
    bytes += entry.keys.capacity() * size_of::<u64>() * 2;
    for root in &cut.roots {
        bytes += size_of::<crate::simulation::parcels::paint::CutRoot>();
        bytes += root.block.outline().len() * (size_of::<Point>() + 1 + size_of::<u32>());
        bytes += root
            .block
            .built()
            .iter()
            .map(|b| polygon(&b.polygon))
            .sum::<usize>();
        if let Some(split) = &root.tree {
            bytes += split.tree.capacity()
                * size_of::<crate::simulation::parcels::box_split::TreeNode>();
            bytes += split
                .tree
                .iter()
                .map(|n| polygon(&n.polygon))
                .sum::<usize>();
        }
    }
    bytes
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

// W2-4 and W2-5 on the benchmark city (its roads read from the file `PARCEL_CITY_ROADS`, round
// B5's), in release: every closed block and part of large land filled with one land use of
// each profile through the fill gesture and noted, the cut of all of them on one worker and on
// eight, both checks of the kernel on every cached cut (each root against its root), the
// bytes the cache holds, and for houses and industry the commit's job after one street
// through a painted block and its adoption. `PARCEL_HEAP_ONLY=houses` (or `industry`) runs
// that land use alone on eight workers and leaks the painted book with its cache, for a
// record-only heap capture; `bare-houses` leaks it without noting the paint, so the difference
// of the two captures' leaked bytes is the cache.
#[test]
#[ignore = "release record on the benchmark city: PARCEL_CITY_ROADS names the file of its roads"]
fn free_parcels_record_on_the_benchmark_city() {
    use crate::simulation::parcels::blocks::bench::{CityRoads, CityStreet};
    use std::sync::Arc;
    let path = std::env::var("PARCEL_CITY_ROADS").expect("PARCEL_CITY_ROADS");
    let city = CityRoads::read(std::path::Path::new(&path)).expect("the city's roads");
    let heap = std::env::var("PARCEL_HEAP_ONLY").ok();
    let bare = heap.as_deref().is_some_and(|h| h.starts_with("bare-"));
    let only = heap.map(|h| h.trim_start_matches("bare-").to_owned());
    let mut graph = city.graph;
    lay_out(&mut graph);
    let mut roadbed = RoadbedSystem::new(512.0);
    roadbed.compile_dirty(&graph);
    let _ = roadbed.take_rebuilt_owners();
    let base = ParcelBook::from_roads(city.world, &graph, &roadbed);
    let blocks: Vec<RoadBlock> = base.store().road_blocks().blocks;
    eprintln!("W2 record: {} blocks", blocks.len());
    let pool = |threads: usize| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
    };
    let uses = [
        ("houses", LandUse::ResidentialLow),
        ("city", LandUse::ResidentialHigh),
        ("shops", LandUse::CommercialLow),
        ("industry", LandUse::IndustrialLow),
    ];
    for (name, land_use) in uses {
        if only.as_deref().is_some_and(|o| o != name) {
            continue;
        }
        // every block filled; the changes written, then noted at once
        let mut painted = base.clone_for_test();
        let mut all = Vec::new();
        let refs: Vec<&RoadBlock> = blocks.iter().collect();
        let (mut scratch, mut out) = (ScanScratch::default(), Vec::new());
        for block in &blocks {
            let Some(at) = inside_point(block) else {
                continue;
            };
            fill_changes(
                painted.raster(),
                &refs,
                at,
                Paint::Land(land_use),
                &mut scratch,
                &mut out,
            );
            for c in &out {
                painted.raster_mut().set(c.texel, c.new);
            }
            all.extend_from_slice(&out);
        }
        let workers: &[usize] = if only.is_some() { &[8] } else { &[1, 8, 1, 8] };
        let mut book = None;
        for &threads in workers {
            let mut b = painted.clone_for_test();
            if bare {
                std::mem::forget(b);
                return;
            }
            let started = Instant::now();
            pool(threads).install(|| b.note_paint(&all));
            eprintln!(
                "W2 record: {name}: the count and cut of every block on {threads} workers {:.1} ms",
                ms(started.elapsed())
            );
            book = Some(b);
        }
        let mut book = book.unwrap();
        if only.is_none() {
            // the cut alone: every block's entry from its counts, without the search and count
            let contents = painted.contents();
            let counted: Vec<(&RoadBlock, PaintCounts)> = (blocks.iter())
                .map(|b| {
                    (
                        b,
                        book.free_block(b.input.key)
                            .map_or_else(Default::default, |e| e.counts),
                    )
                })
                .collect();
            for threads in [1, 8, 1, 8] {
                let started = Instant::now();
                let made: usize = pool(threads).install(|| {
                    use rayon::prelude::*;
                    (counted.par_iter())
                        .filter_map(|(b, c)| {
                            super::free::entry_of(
                                &contents.raster,
                                b,
                                *c,
                                &contents.built,
                                painted.world(),
                            )
                        })
                        .count()
                });
                eprintln!(
                    "W2 record: {name}: the cut alone of {made} blocks on {threads} workers {:.1} ms",
                    ms(started.elapsed())
                );
            }
        }
        let entries = book.contents().free.blocks();
        let parcels: usize = entries.values().map(|e| e.cut.free as usize).sum();
        let bytes: usize = entries.values().map(entry_bytes).sum();
        eprintln!(
            "W2 record: {name}: {} painted blocks, {parcels} free parcels, {bytes} bytes walked: {:.0} a block, {:.0} a parcel",
            entries.len(),
            bytes as f64 / entries.len() as f64,
            bytes as f64 / parcels.max(1) as f64
        );
        if only.is_some() {
            // the cache stays allocated to the end of the capture
            std::mem::forget(book);
            continue;
        }
        let [free, roots, rooted, outside] = check_cuts(&book);
        eprintln!(
            "W2 record: {name}: both checks clean on every root of every cached cut: {free} free parcels, {roots} roots, {rooted} blocks given roots, {outside} cuts with a parcel outside the whole block"
        );
        if !matches!(name, "houses" | "industry") {
            continue;
        }
        // the commit's job after one street through a painted block, and its adoption
        // the first road the street can be drawn from, as the store's benchmark tries them
        let after = (CityStreet::Through.candidates(&graph).into_iter())
            .take(24)
            .find_map(|edge| {
                let mut after = graph.clone();
                CityStreet::Through.draw(&mut after, edge)?;
                lay_out(&mut after);
                Some(after)
            })
            .expect("a street through a block");
        let mut live = roadbed.clone();
        let (mut jobs, mut adopts, mut cuts) = (Vec::new(), Vec::new(), Vec::new());
        for sample in 0..20 {
            let drawn = sample % 2 == 0;
            let restore = commit_roads(
                if drawn { &graph } else { &after },
                if drawn { &after } else { &graph },
                &mut live,
            );
            let now = if drawn { &after } else { &graph };
            let rebuilt = live.take_rebuilt_owners();
            let before = book.free_counters().cuts;
            book.note_rebuilt(now, &rebuilt, live.generation());
            // the job on the background pool, waited for outside the pools as the frame waits
            book.spawn(Arc::new(now.clone()), Arc::new(live.clone()));
            if let Some(completion) = book.completion() {
                completion.wait();
            }
            let adoption = book.adopt(now, &live);
            jobs.push(adoption.job_ms);
            adopts.push(adoption.adopt_ms);
            cuts.push(book.free_counters().cuts - before);
            let _ = restore;
        }
        let median = |v: &mut Vec<f64>| {
            v.sort_by(f64::total_cmp);
            (v[v.len() / 2], v[v.len() - 1])
        };
        let ((job, job_worst), (adopt, adopt_worst)) = (median(&mut jobs), median(&mut adopts));
        eprintln!(
            "W2 record: {name}: a street through a painted block and its removal, 20 jobs on 8 workers: job median {job:.2} ms, worst {job_worst:.2} ms; adoption median {:.4} ms, worst {:.4} ms; blocks cut a job {cuts:?}",
            adopt, adopt_worst
        );
    }
}

// A point of `block` that its outline holds, in world millimetres: the middle of the first
// texel row's span the row scan finds, or `None` for a block that holds no texel centre.
pub(crate) fn inside_point(block: &RoadBlock) -> Option<Point> {
    let outline = &block.input.outline;
    let (lo, hi) = outline.iter().fold((i64::MAX, i64::MIN), |(lo, hi), p| {
        (lo.min(p[1]), hi.max(p[1]))
    });
    let y = (lo + hi) / 2;
    // the crossings of the row at the middle height, sorted: the land lies between pairs
    let n = outline.len();
    let mut xs: Vec<i128> = Vec::new();
    for i in 0..n {
        let (a, b) = (outline[i], outline[(i + 1) % n]);
        if (a[1] <= y) != (b[1] <= y) {
            let t = i128::from(y - a[1]) * i128::from(b[0] - a[0]) / i128::from(b[1] - a[1]);
            xs.push(i128::from(a[0]) + t);
        }
    }
    xs.sort_unstable();
    let x = ((xs.first()? + xs.get(1)?) / 2) as i64;
    let local = [x, y];
    crate::simulation::parcels::paint::holds(outline, local)
        .then_some([x + block.origin[0], y + block.origin[1]])
}
