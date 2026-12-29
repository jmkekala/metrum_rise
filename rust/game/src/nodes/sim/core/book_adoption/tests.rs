// SPDX-License-Identifier: GPL-3.0-or-later

//! The parcel book in the running game (`PARCEL-06` round W1, `docs/parcels.md` section 19.9):
//! its block store against blocks from nothing after every kind of road edit made through the
//! game's own paths, the products of those paths with the book and without it, the order of
//! adoptions and the worker count, a load during a running job, and an idle game.

use super::super::frame::FRAME_DT_S;
use super::super::populated_city::{row_z_for, zoned_city};
use super::super::road_commit::RoadCommitRequest;
use super::super::state::SimCore;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::roundabouts::{
    RoundaboutRequest, RoundaboutSite, default_diameter_m,
};
use crate::simulation::network::types::EdgeClass;
use crate::simulation::parcels::blocks::{RoadBlock, RoadBlocks, blocks_from_roads};
use crate::simulation::parcels::book::check_store;
use godot::prelude::Vector3;
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

// The zoned street grid of the populated city on parcels (`PARCEL-12` round p12-P1-3; the cell
// tests' grid of `road_marks.rs` before): cross streets at x = -H, 0 and H, banded rows, the
// middle row continuing west to the border as the trunk, every free parcel built.
const SIDE_M: f32 = 800.0;
const H: f32 = SIDE_M * 0.5;

fn row(row: usize) -> f32 {
    row_z_for(SIDE_M)[row]
}

fn trunk_z() -> f32 {
    let rows = row_z_for(SIDE_M);
    rows[rows.len() / 2]
}

fn live(graph: &RegionGraph, node: u32) -> bool {
    (node as usize) < graph.node_adjacency_count()
        && graph
            .node_adjacency(node)
            .iter()
            .any(|&edge| !graph.edge(edge).deleted)
}

fn node_at(core: &SimCore, x: f32, z: f32) -> u32 {
    let graph = &core.region_graph;
    let node = (0..graph.node_count() as u32)
        .filter(|&node| live(graph, node))
        .min_by(|&a, &b| {
            let distance = |node: u32| {
                let pos = graph.node(node).pos;
                (pos.x - x).hypot(pos.z - z)
            };
            distance(a).total_cmp(&distance(b))
        })
        .expect("a live node");
    let pos = graph.node(node).pos;
    assert!((pos.x - x).hypot(pos.z - z) < 1.0, "no node at ({x}, {z})");
    node
}

fn edge_between(core: &SimCore, a: (f32, f32), b: (f32, f32)) -> usize {
    let graph = &core.region_graph;
    let (a, b) = (node_at(core, a.0, a.1), node_at(core, b.0, b.1));
    (graph.node_adjacency(a).iter().copied())
        .find(|&id| {
            let edge = graph.edge(id);
            !edge.deleted && {
                let ends = [edge.start_node, edge.end_node].map(|n| graph.get_valid_node(n));
                ends == [a, b] || ends == [b, a]
            }
        })
        .expect("a road between the nodes")
}

fn point(core: &SimCore, x: f32, z: f32) -> Vector3 {
    Vector3::new(x, core.heightmap.sample_height_world(x, z), z)
}

// A 1 + 1 stroke through the game's commit, as the road tool submits it.
fn commit(core: &mut SimCore, from: (f32, f32), to: (f32, f32)) {
    let outcome = try_commit(core, from, to);
    assert!(outcome.committed, "{}", outcome.rejection);
}

fn try_commit(
    core: &mut SimCore,
    from: (f32, f32),
    to: (f32, f32),
) -> super::super::road_commit::RoadCommitOutcome {
    let points = vec![point(core, from.0, from.1), point(core, to.0, to.1)];
    core.commit_road(
        RoadCommitRequest {
            points,
            fwd_lanes: 1,
            bkw_lanes: 1,
            snap_to_existing_roads: true,
            profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
            median: None,
            parking: crate::simulation::network::graph::RoadParking::NONE,
            attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
            preview: None,
        },
        Instant::now(),
        Default::default(),
    )
}

// The world line x = 384 m of the test city's world (its origin is a whole number of 512 m
// cells west of it), where a road crosses from one world cell into the next.
fn cell_line_x(core: &SimCore) -> f32 {
    let world = *core.parcels.world();
    let cells = (384_000 - world.origin[0]).div_euclid(512_000);
    (world.origin[0] + cells * 512_000) as f32 / 1000.0
}

// One road edit of the list, by the game's own path: what the simulation thread runs for the
// command, with the publication it ends with.
type Edit = (&'static str, fn(&mut SimCore));

// Draw, undo, the same stroke again (the game has no road redo: a commit is how a player redoes
// it), a street through a block, its bulldoze, the no-build flag set and cleared, a bridge and
// back, a roundabout and its undo, a road across a world cell line.
fn edits() -> Vec<Edit> {
    vec![
        ("T split", |core| {
            let (x, t) = (-H - 100.0, trunk_z());
            commit(core, (x, t), (x, t + 120.0));
        }),
        ("undo of the T split", |core| {
            assert!(core.undo_action_internal());
            core.finalize_network_render_products();
        }),
        ("T split again", |core| {
            let (x, t) = (-H - 100.0, trunk_z());
            commit(core, (x, t), (x, t + 120.0));
        }),
        ("a street through a block", |core| {
            commit(core, (-H + 60.0, row(1)), (-H + 60.0, row(2)));
        }),
        ("bulldoze of that street", |core| {
            let edge = edge_between(core, (-H + 60.0, row(1)), (-H + 60.0, row(2)));
            assert!(core.bulldoze_road_edge_for_test(edge));
            core.finalize_network_render_products();
        }),
        ("no-build flag set", |core| {
            let edge = edge_between(core, (-H, row(3)), (0.0, row(3)));
            core.set_no_building_spawn_internal(edge as i32, true);
            assert!(core.region_graph.edge(edge).no_building_spawn);
        }),
        ("no-build flag cleared", |core| {
            let edge = edge_between(core, (-H, row(3)), (0.0, row(3)));
            core.set_no_building_spawn_internal(edge as i32, false);
        }),
        ("a street becomes a bridge", |core| {
            let edge = edge_between(core, (H, row(5)), (H, row(6)));
            assert!(core.set_edge_class_internal(edge as i32, 1));
            core.finalize_network_render_products();
            assert_eq!(core.region_graph.edge(edge).class, EdgeClass::Bridge);
        }),
        ("the bridge a street again", |core| {
            let edge = edge_between(core, (H, row(5)), (H, row(6)));
            assert!(core.set_edge_class_internal(edge as i32, 0));
            core.finalize_network_render_products();
        }),
        ("a roundabout", |core| {
            let node = node_at(core, 0.0, row(4));
            let request = RoundaboutRequest {
                site: RoundaboutSite::Junction(node),
                diameter_m: default_diameter_m(1),
            };
            assert!(core.place_roundabout_internal(request));
            core.finalize_network_render_products();
        }),
        ("undo of the roundabout", |core| {
            assert!(core.undo_action_internal());
            core.finalize_network_render_products();
        }),
        ("a road across a world cell line", |core| {
            let (x, z) = (cell_line_x(core), row(0) - 120.0);
            commit(core, (x - 60.0, z), (x + 60.0, z));
        }),
    ]
}

fn city() -> SimCore {
    let mut core = zoned_city(SIDE_M);
    // The player's edits record undo.
    core.benchmark_mode = false;
    // The grid's own publication: the store from nothing.
    core.finalize_network_render_products();
    core.adopt_book_and_seal_take();
    core
}

// Adopts the book and compares its store with blocks made from nothing on the live roads.
fn check(core: &mut SimCore, name: &str) {
    core.adopt_book_and_seal_take();
    assert!(
        core.parcels.is_current(),
        "{name}: the book read every edit"
    );
    let world = *core.parcels.world();
    check_store(
        core.parcels.store(),
        &core.region_graph,
        &core.transit_network.roadbed,
        &world,
    );
}

// The keys whose blocks differ between two lists of blocks, as sets per key.
fn changed_between(before: &RoadBlocks, after: &RoadBlocks) -> BTreeSet<u64> {
    let by_key = |blocks: &RoadBlocks| {
        let mut map: BTreeMap<u64, Vec<RoadBlock>> = BTreeMap::new();
        for block in &blocks.blocks {
            map.entry(block.input.key).or_default().push(block.clone());
        }
        map
    };
    let (a, b) = (by_key(before), by_key(after));
    let keys: BTreeSet<u64> = a.keys().chain(b.keys()).copied().collect();
    keys.into_iter()
        .filter(|key| {
            let (x, y) = (a.get(key), b.get(key));
            match (x, y) {
                (Some(x), Some(y)) => {
                    x.len() != y.len() || x.iter().any(|block| !y.contains(block))
                }
                _ => true,
            }
        })
        .collect()
}

fn from_nothing(core: &SimCore) -> RoadBlocks {
    let world = *core.parcels.world();
    blocks_from_roads(&core.region_graph, &core.transit_network.roadbed, &world)
}

// W1-1: after every edit, and after a save and a load of the city, the book's store is blocks
// from nothing, whole, with the block indices the paint reads; the keys it reports changed are
// the keys whose blocks the edit changed (exactly, when one update read the edit).
#[test]
fn the_book_follows_every_road_edit_of_the_game() {
    let mut core = city();
    check(&mut core, "the grid");
    let mut before = from_nothing(&core);
    assert!(before.defects.is_empty() && before.blocks.len() > 10);
    for (name, edit) in edits() {
        core.parcels.hooks.changed.clear();
        let counters = core.parcels.counters();
        let curbs_made = core.parcels.store().counters().curbs_made;
        edit(&mut core);
        check(&mut core, name);
        let after = from_nothing(&core);
        let want = changed_between(&before, &after);
        let got: BTreeSet<u64> = core.parcels.hooks.changed.iter().copied().collect();
        assert!(
            got.is_superset(&want),
            "{name}: changed keys {got:?} against {want:?}"
        );
        let now = core.parcels.counters();
        if now.jobs + now.updates_in_place == counters.jobs + counters.updates_in_place + 1 {
            assert_eq!(got, want, "{name}: changed keys");
        }
        // an edit on open land changes its curb, not a block: the store makes no block of open
        // land since round U4 (`docs/parcels.md` 20.32)
        let curb_changed = core.parcels.store().counters().curbs_made > curbs_made;
        assert!(
            !want.is_empty() || curb_changed,
            "{name}: the edit changes blocks or open land's curb"
        );
        before = after;
    }

    // A save and a load of that city: the loaded book's store is made from nothing and is the
    // running one's, block for block; it then follows an edit as before.
    let held = core.parcels.store().road_blocks();
    let path =
        std::env::temp_dir().join(format!("metrum_parcel_book_{}.sqlite", std::process::id()));
    let path_text = path.to_str().expect("a path").to_owned();
    core.save_game_settled_at(&path_text, None, 0)
        .expect("saved");
    core.load_game_internal(&path_text).expect("loaded");
    let _ = std::fs::remove_file(&path);
    check(&mut core, "the load");
    assert!(
        core.parcels.store().road_blocks() == held,
        "the load's blocks"
    );
    // the load's roadbed record of every owner is the one the store was made from
    let counters = core.parcels.counters();
    core.publish_road_tool_view();
    assert_eq!(
        core.parcels.counters(),
        counters,
        "the load's record is read once"
    );
    core.benchmark_mode = false;
    let (x, t) = (-H - 200.0, trunk_z());
    commit(&mut core, (x, t), (x, t - 90.0));
    check(&mut core, "a T split after the load");
}

// The products the edits leave in the game: buildings, entrances, roads and the
// undo history, adopted as every reader adopts.
fn products(core: &mut SimCore) -> Vec<u64> {
    core.adopt_book_and_seal_take();
    let hash = |value: &dyn std::fmt::Debug| crate::debug::work::debug_hash(value);
    let attachments: Vec<_> = (core.allocator.buildings.iter())
        .map(|b| (b.parcel_id, b.edge_idx, b.frontage_t.to_bits()))
        .collect();
    vec![
        hash(&attachments),
        hash(&core.allocator.entrances),
        core.undo_stack.len() as u64,
        core.region_graph.node_count() as u64,
        core.region_graph.edge_count() as u64,
        core.transit_network.roadbed.generation(),
        core.treasury.balance.to_bits(),
        core.allocator.buildings.len() as u64,
    ]
}

// W1-2: every edit's products are the same with the book as without it, and so are a few frames
// after the edits.
#[test]
fn nothing_else_moves_with_the_book() {
    let mut cores = [false, true].map(|off| {
        let mut core = city();
        core.parcels.hooks.off = off;
        core.time.speed_multiplier = 1.0;
        core
    });
    let first = cores.each_mut().map(products);
    assert_eq!(first[0], first[1]);
    for (name, edit) in edits() {
        for core in &mut cores {
            edit(core);
        }
        let [with, without] = cores.each_mut().map(products);
        assert_eq!(
            with, without,
            "{name}: the game's products with the book and without"
        );
    }
    assert!(cores[0].parcels.counters().jobs > 0);
    assert_eq!(cores[1].parcels.counters().jobs, 0);
    for core in &mut cores {
        for _ in 0..4 {
            core.step_frame(FRAME_DT_S);
        }
    }
    let [with, without] = cores.each_mut().map(products);
    assert_eq!(with, without, "frames after the edits");
}

// How the jobs are adopted (W1-6).
#[derive(Clone, Copy, Debug)]
enum Adopted {
    // after every edit at once
    AtOnce,
    // late: each job sleeps first, and the next edit's own adoption takes it
    Late,
    // the edits' marks pile up and one update reads them at the end
    Piled,
}

fn final_store(adopted: Adopted, workers: usize) -> (RoadBlocks, String) {
    let mut core = city();
    match adopted {
        Adopted::AtOnce => {}
        Adopted::Late => core.parcels.hooks.job_delay = Some(Duration::from_millis(40)),
        Adopted::Piled => core.parcels.hooks.hold = true,
    }
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(workers)
        .build()
        .expect("a worker pool");
    pool.install(|| {
        for (_, edit) in edits() {
            edit(&mut core);
            if matches!(adopted, Adopted::AtOnce) {
                core.adopt_book_and_seal_take();
            }
        }
    });
    core.adopt_book_and_seal_take();
    if matches!(adopted, Adopted::Piled) {
        assert!(!core.parcels.is_current(), "the edits' marks waited");
        let (graph, roadbed) = (&core.region_graph, &core.transit_network.roadbed);
        core.parcels.let_go(graph, roadbed);
    }
    check(&mut core, &format!("{adopted:?} on {workers}"));
    let store = core.parcels.store();
    (store.road_blocks(), store.state())
}

// W1-6: the same edits give the same store, bit for bit with everything it holds, whether each
// job is adopted at once or late or the edits pile up for one update, on one worker or eight.
#[test]
fn the_book_does_not_depend_on_adoptions_or_workers() {
    // the three cities side by side, each on its own thread
    let variants = [
        (Adopted::AtOnce, 1),
        (Adopted::Late, 8),
        (Adopted::Piled, 8),
    ];
    let stores: Vec<(RoadBlocks, String)> = std::thread::scope(|scope| {
        let runs: Vec<_> = (variants.iter())
            .map(|&(adopted, workers)| scope.spawn(move || final_store(adopted, workers)))
            .collect();
        runs.into_iter()
            .map(|run| run.join().expect("a variant's run"))
            .collect()
    });
    for (store, (adopted, workers)) in stores.iter().zip(variants).skip(1) {
        assert!(*store == stores[0], "{adopted:?} on {workers} workers");
    }
}

// W1-6: a load while a commit's job runs drops the job with the book it replaces; the loaded
// book is the saved city's, and the job's end changes nothing.
#[test]
fn a_load_drops_a_running_job() {
    let mut core = city();
    let saved = core.parcels.store().road_blocks();
    let path = std::env::temp_dir().join(format!(
        "metrum_parcel_book_drop_{}.sqlite",
        std::process::id()
    ));
    let path_text = path.to_str().expect("a path").to_owned();
    core.save_game_settled_at(&path_text, None, 0)
        .expect("saved");
    core.benchmark_mode = false;
    core.parcels.hooks.job_delay = Some(Duration::from_millis(200));
    let (x, t) = (-H - 100.0, trunk_z());
    commit(&mut core, (x, t), (x, t + 120.0));
    assert!(core.parcels.in_job(), "the commit's job runs");
    core.load_game_internal(&path_text).expect("loaded");
    let _ = std::fs::remove_file(&path);
    assert!(!core.parcels.in_job(), "the load dropped the job");
    check(&mut core, "the load");
    assert!(core.parcels.store().road_blocks() == saved);
    // the dropped job ends on its own; nothing waits for it
    std::thread::sleep(Duration::from_millis(300));
    check(&mut core, "after the dropped job ended");
}

// `PARCEL-100`: an edit published while a commit's job still runs waits for the job before it enters
// the pool, where the rebuild adopts the book.
#[test]
fn a_publication_waits_for_a_running_job_outside_the_pool() {
    let mut core = city();
    core.parcels.hooks.job_delay = Some(Duration::from_secs(1));
    let (x, t) = (-H - 100.0, trunk_z());
    commit(&mut core, (x, t), (x, t + 120.0));
    assert!(core.parcels.in_job(), "the commit's job runs");
    core.finalize_network_render_products();
    assert!(!core.parcels.in_job(), "the publication adopted the book");
    check(&mut core, "the publication");
}

// W1-3 in the default suite: frames with no road edit call nothing of the book. The populated
// city's day is the release test below.
#[test]
fn idle_frames_call_nothing_of_the_book() {
    let mut core = city();
    core.time.speed_multiplier = 1.0;
    let (book, store) = (core.parcels.counters(), core.parcels.store().counters());
    for _ in 0..60 {
        core.step_frame(FRAME_DT_S);
    }
    assert_eq!(core.parcels.counters(), book);
    assert_eq!(core.parcels.store().counters(), store);
}

// The two streets of the store's benchmark (`parcels::blocks::bench::CityStreet`) as strokes the
// game commits: from the middle of a road across the block on its left to the next road (both
// split), or 80 m west out of the city's westmost north-south road. `None` when the road gives
// none.
fn city_stroke(graph: &RegionGraph, edge: usize, through: bool) -> Option<[(f32, f32); 2]> {
    let geometry = &graph.edge(edge).geometry;
    let segment = (geometry.len() - 1) / 2;
    let (a, b) = (geometry[segment], geometry[segment + 1]);
    let from = (a + b) / 2.0;
    if !through {
        if (a.x - b.x).abs() > 0.1 * (a.z - b.z).abs() {
            return None;
        }
        return Some([(from.x, from.z), (from.x - 80.0, from.z)]);
    }
    let (dx, dz) = (f64::from(b.x - a.x), f64::from(b.z - a.z));
    let length = dx.hypot(dz);
    let (nx, nz) = (-dz / length, dx / length);
    let mut hit: Option<f64> = None;
    for other in 0..graph.edge_count() {
        let e = graph.edge(other);
        if other == edge || e.deleted {
            continue;
        }
        for pair in e.geometry.windows(2) {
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
                && hit.is_none_or(|h| t < h)
            {
                hit = Some(t);
            }
        }
    }
    let t = hit? as f32;
    let to = (from.x + nx as f32 * t, from.z + nz as f32 * t);
    Some([(from.x, from.z), to])
}

// Release record of round W1 on the benchmark city (`PopulatedCity::build(30_000)`): the
// book's counters over a simulated day with no road edit (W1-3); per sample of each of the two
// streets the job's own time, the frame's wait for it and the adoption (W1-4); the store made
// from nothing as a load makes it; and what one edit costs while a bridge whose two mouths meet
// holds the store in its whole rebuild (`PARCEL-17`, risk 4 of section 19.11). Run under the
// run lock: the city takes minutes and gigabytes. `METRUM_W1_SAMPLES` samples a street
// (default 20).
#[test]
#[ignore = "release record of PARCEL-06 round W1 on the 30k benchmark city"]
// Runtime guard: the ignored record must still compile in a debug test build.
#[allow(clippy::assertions_on_constants)]
fn parcel_book_record_on_the_benchmark_city() {
    use crate::nodes::sim::core::PopulatedCity;
    use crate::simulation::parcels::blocks::bench::{CityStreet, commit_roads, lay_out};
    use crate::simulation::parcels::book::ParcelBook;
    assert!(!cfg!(debug_assertions), "a release record");
    let samples: usize = std::env::var("METRUM_W1_SAMPLES")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(20);
    let started = Instant::now();
    let (mut core, _) = PopulatedCity::build(30_000).into_core();
    eprintln!(
        "W1_CITY {{\"build_s\":{:.1}}}",
        started.elapsed().as_secs_f64()
    );
    core.adopt_book_and_seal_take();
    // round P74-B1: the holes of the overlay's rounding dropped by the city's making
    eprintln!("P74_HOLES_DROPPED city {:?}", crate::simulation::parcels::blocks::holes_dropped());
    let world = *core.parcels.world();

    // W1-3: a simulated day of the populated city with no road edit.
    let (book, store) = (core.parcels.counters(), core.parcels.store().counters());
    let (mut hours, mut frames) = (0, 0);
    let day = Instant::now();
    while hours < 24 {
        hours += core.step_frame(FRAME_DT_S).hourly_ticks;
        frames += 1;
    }
    eprintln!(
        "W1_IDLE {}",
        serde_json::json!({"frames": frames, "seconds": day.elapsed().as_secs_f64(),
            "book_calls_before": format!("{book:?}"), "book_calls_after": format!("{:?}", core.parcels.counters()),
            "store_updates": core.parcels.store().counters().updates - store.updates})
    );
    assert_eq!(
        core.parcels.counters(),
        book,
        "an idle day calls nothing of the book"
    );
    assert_eq!(core.parcels.store().counters(), store);

    // The store from nothing, as a load makes it.
    for _ in 0..3 {
        let made = Instant::now();
        let fresh =
            ParcelBook::from_roads(world, &core.region_graph, &core.transit_network.roadbed);
        let ms = made.elapsed().as_secs_f64() * 1000.0;
        eprintln!(
            "W1_LOAD {}",
            serde_json::json!({"from_nothing_ms": ms, "blocks": fresh.store().road_blocks().blocks.len(),
                "workers": crate::thread_pools::install(rayon::current_num_threads)})
        );
    }

    // W1-4: the two streets, committed and undone, each sample's job, wait and adoption.
    core.benchmark_mode = false;
    for (name, through) in [("through", true), ("out", false)] {
        let street = if through {
            CityStreet::Through
        } else {
            CityStreet::Out
        };
        // the first road whose street the commit takes (a placed building's lot refuses it)
        let mut stroke = None;
        for edge in street.candidates(&core.region_graph) {
            let Some(tried) = city_stroke(&core.region_graph, edge, through) else {
                continue;
            };
            if try_commit(&mut core, tried[0], tried[1]).committed {
                core.adopt_book_and_seal_take();
                assert!(core.undo_action_internal());
                core.finalize_network_render_products();
                stroke = Some(tried);
                break;
            }
        }
        let stroke = stroke.expect("a road for the street");
        eprintln!(
            "W1_STREET {}",
            serde_json::json!({"street": name, "stroke": format!("{stroke:?}")})
        );
        for sample in 0..samples {
            let counters = core.parcels.store().counters();
            commit(&mut core, stroke[0], stroke[1]);
            let waited = Instant::now();
            if let Some(completion) = core.parcel_book_completion() {
                completion.wait();
            }
            let wait_ms = waited.elapsed().as_secs_f64() * 1000.0;
            let adopted = core.adopt_parcel_book();
            let did = core.parcels.store().counters();
            assert!(adopted.adopted);
            eprintln!(
                "W1_ADOPT {}",
                serde_json::json!({"street": name, "sample": sample, "job_ms": adopted.job_ms,
                    "frame_wait_ms": wait_ms, "adopt_ms": adopted.adopt_ms,
                    "in_place_ms": adopted.in_place_ms,
                    "pieces_read": did.pieces_read - counters.pieces_read,
                    "closed_made": did.closed_made - counters.closed_made,
                    "cells_marked": did.cells_marked - counters.cells_marked,
                    "changed_keys": core.parcels.store().changed_keys().len()})
            );
            core.adopt_book_and_seal_take();
            assert!(core.undo_action_internal());
            core.finalize_network_render_products();
            core.step_frame(FRAME_DT_S);
        }
    }

    // `PARCEL-17`: a short bridge between two new streets in open land west of the city, as the
    // store's test builds it (`a_bridge_whose_two_mouths_meet_gives_two_wall_runs_on_one_row`),
    // drawn into a copy of the city's records, the first length whose mouths meet; then three
    // streets through blocks, each timed in that store and in one without the bridge.
    let workers = crate::thread_pools::install(rayon::current_num_threads);
    for length in [18.0, 12.0, 24.0] {
        let mut bridged = with_short_bridge(&core, length);
        let irregular = bridged.0.irregular();
        eprintln!(
            "W1_PARCEL17 {}",
            serde_json::json!({"length_m": length, "irregular": irregular})
        );
        if irregular.is_none() {
            continue;
        }
        let mut plain = (
            core.parcels.store().clone(),
            core.transit_network.roadbed.snapshot(),
            core.region_graph.clone(),
        );
        for sample in 0..3 {
            let mut times = [0.0; 2];
            for (index, (store, roadbed, graph)) in
                [&mut bridged, &mut plain].into_iter().enumerate()
            {
                let before = graph.clone();
                // the street at the first road from the sample's place in the list it is drawn at
                let drawn = (CityStreet::Through
                    .candidates(graph)
                    .into_iter()
                    .skip(7 * sample))
                .find_map(|edge| CityStreet::Through.draw(graph, edge));
                drawn.expect("a street through a block");
                lay_out(graph);
                let _ = commit_roads(&before, graph, roadbed);
                store.note_rebuilt(graph, &roadbed.take_rebuilt_owners());
                let timed = Instant::now();
                store.update(graph, roadbed);
                times[index] = timed.elapsed().as_secs_f64() * 1000.0;
            }
            eprintln!(
                "W1_PARCEL17 {}",
                serde_json::json!({"sample": sample, "bridged_update_ms": times[0],
                    "plain_update_ms": times[1], "irregular": bridged.0.irregular(),
                    "full_rebuilds": bridged.0.counters().full_rebuilds, "workers": workers})
            );
        }
        break;
    }
    eprintln!("P74_HOLES_DROPPED end {:?}", crate::simulation::parcels::blocks::holes_dropped());
}

// A copy of `core`'s roads with a bridge `length` metres long between the middles of two new
// streets of 60 m in open land west of the city, the store brought up to date on it.
fn with_short_bridge(
    core: &SimCore,
    length: f32,
) -> (
    crate::simulation::parcels::blocks::BlockStore,
    crate::simulation::network::roadbed::RoadbedSystem,
    RegionGraph,
) {
    use crate::simulation::parcels::blocks::bench::{CityStreet, commit_roads, lay_out};
    let mut store = core.parcels.store().clone();
    let mut roadbed = core.transit_network.roadbed.snapshot();
    let mut graph = core.region_graph.clone();
    let world = *core.parcels.world();
    let like = CityStreet::Out.candidates(&graph)[0];
    let x0 = (world.origin[0] as f32) / 1000.0 + 200.0;
    let z0 = trunk_like_z(&graph, like);
    let before = graph.clone();
    let street = |graph: &mut RegionGraph, a: u32, b: u32, bridge: bool| {
        let (pa, pb) = (graph.node(a).pos, graph.node(b).pos);
        let mut edge = graph.edge(like).clone();
        edge.start_node = a;
        edge.end_node = b;
        edge.geometry = vec![pa, pb];
        edge.physical_geometry = vec![pa, pb];
        edge.pocket = None;
        if bridge {
            edge.class = EdgeClass::Bridge;
        }
        graph.add_edge(edge);
    };
    let node = |graph: &mut RegionGraph, x: f32, z: f32| {
        let y = core.heightmap.sample_height_world(x, z);
        graph.add_node(
            Vector3::new(x, y, z),
            crate::simulation::network::types::NodeType::Junction,
        )
    };
    let mid = [node(&mut graph, x0, z0), node(&mut graph, x0 + length, z0)];
    for (x, m) in [(x0, mid[0]), (x0 + length, mid[1])] {
        let (s, n) = (
            node(&mut graph, x, z0 - 30.0),
            node(&mut graph, x, z0 + 30.0),
        );
        street(&mut graph, m, s, false);
        street(&mut graph, m, n, false);
    }
    street(&mut graph, mid[0], mid[1], true);
    lay_out(&mut graph);
    let _ = commit_roads(&before, &graph, &mut roadbed);
    store.note_rebuilt(&graph, &roadbed.take_rebuilt_owners());
    store.update(&graph, &roadbed);
    (store, roadbed, graph)
}

// The z of the middle of road `edge`.
fn trunk_like_z(graph: &RegionGraph, edge: usize) -> f32 {
    let geometry = &graph.edge(edge).geometry;
    geometry[geometry.len() / 2].z
}
