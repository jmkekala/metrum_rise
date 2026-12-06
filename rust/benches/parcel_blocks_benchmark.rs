// SPDX-License-Identifier: GPL-3.0-or-later

//! Block store benchmark (`PARCEL-06` round B5): the performance contract of `docs/parcels.md`
//! section 3.12 measured on the populated benchmark city's roads.
//!
//! **The workload.** The road graph of `PopulatedCity::build(30_000)` (1,218 roads, 630
//! blocks), laid out and compiled from nothing as the store's tests do, on three backgrounds
//! with the edited neighbourhood at the same coordinates and under the same ids: the city with
//! every road of its far half removed (`half`), as it is (`whole`) and with a copy of the
//! whole city standing beside it (`double`). The block work reads roads, never buildings, so
//! the background that can cost it anything is roads. Two edits, each the first road of its
//! list at which the edit is what it should be on all three backgrounds: a street through one
//! closed block inside the city (`through`), and a street of 80 m out of the city's west edge
//! into open land (`out`, large land).
//!
//! **One sample** is one cycle on one background: the street is drawn (the roadbed compiles
//! and installs the pieces of the changed records, the store is told the rebuilt owners), the
//! store is brought up to date (the block work: this is what is timed), the street is undone
//! (the roadbed swaps the old pieces back, the store is told) and the store is brought up to
//! date again (timed apart, as the undo's block work). The backgrounds take turns sample by
//! sample, so a drift of the machine falls on all three alike. Every sample's counters must be
//! the first sample's, or the run stops: a time is never recorded for work that did not run.
//!
//! The city takes about a minute and several gigabytes to build. `PARCEL_BLOCKS_CITY` names a
//! file of its roads (`CityRoads`); `--prepare` writes it, every other mode reads it, and a
//! mode that finds no such variable builds the city itself.
//!
//! Modes, each leaving Criterion out but the last:
//!
//! - `--prepare [RESIDENTS]` builds the city and writes its roads to `PARCEL_BLOCKS_CITY`.
//! - `--record [SAMPLES]` prints the record of section 3.12, one `PARCEL06_B5_*` line each:
//!   setup times, then per edit, worker count and background the counters and the median,
//!   95th percentile and worst time of the block work; the products (the store against blocks
//!   from nothing, the neighbourhood's blocks against the whole city's); what an adoption has
//!   to put in place; and the whole city from nothing, blocks and free parcels.
//! - `--passes MODE STREET BACKGROUND N` runs `N` passes on one worker and exits, for
//!   `heaptrack --record-only` (two runs with different `N` give one pass by their difference,
//!   the loading apart) and for `perf record`. Modes: `cycle` (a sample as above), `roads`
//!   (the roadbed's half alone: draw, undo), `draw` (a copy of the store, the street drawn,
//!   the copy brought up to date, the street undone) and `hold` (the same without the update:
//!   `draw` less `hold` is one update after the edit), `idle` (an update with nothing noted).
//! - `--heap STAGE BACKGROUND` builds the roads and their roadbed (`roads`) or the store as
//!   well (`store`), leaves them standing and exits: under `heaptrack` the difference of the
//!   two runs is the store's memory and the allocations of making it from nothing.
//! - `--city-record FILE [laid]` writes the whole city's blocks from nothing as the tests'
//!   products record writes them (`blocks/tests.rs`), one hash a block and one for the list;
//!   with `laid` the graph is laid out again first, as in every other mode.
//! - With none of these, Criterion times the block work of both edits on the three
//!   backgrounds on one worker, and blocks from nothing.
//!
//! Cost of the block work: stated at `BlockStore::update`. The numbers are a record, not a
//! frame budget: nothing in the game calls the store.

use criterion::{BenchmarkId, Criterion, black_box, criterion_group};
use metrum_rise::simulation::network::graph::RegionGraph;
use metrum_rise::simulation::network::roadbed::{RoadbedRestore, RoadbedSystem};
use metrum_rise::simulation::parcels::blocks::bench::{
    CityRoads, CityStreet, city_variant, commit_roads, lay_out, wide_world,
};
use metrum_rise::simulation::parcels::blocks::{
    BlockLand, BlockStore, RoadBlock, RoadBlocks, StoreCounters, WorldFrame, blocks_from_roads,
};
use metrum_rise::simulation::parcels::{Block, EdgeKind, Point, Profile, StreetSide, split_block};
use rayon::prelude::*;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const BACKGROUNDS: [&str; 3] = ["half", "whole", "double"];
const STREETS: [(&str, CityStreet); 2] =
    [("through", CityStreet::Through), ("out", CityStreet::Out)];
const PROFILES: [(&str, Profile); 4] = [
    ("houses", Profile::HOUSES),
    ("city", Profile::CITY),
    ("industry", Profile::INDUSTRY),
    ("shops", Profile::SHOPS),
];
// Samples per background of one row of the record, after the warm-up.
const SAMPLES: usize = 400;
const WARM_UP: usize = 40;

fn city_file() -> Option<PathBuf> {
    std::env::var_os("PARCEL_BLOCKS_CITY").map(PathBuf::from)
}

// The benchmark city's roads: read from `PARCEL_BLOCKS_CITY`, or built.
fn city_roads() -> CityRoads {
    match city_file() {
        Some(path) => CityRoads::read(&path).expect("the file PARCEL_BLOCKS_CITY names"),
        None => {
            eprintln!("parcel_blocks: PARCEL_BLOCKS_CITY is not set; building the 30k city");
            CityRoads::build(30_000)
        }
    }
}

fn pool(workers: usize) -> rayon::ThreadPool {
    rayon::ThreadPoolBuilder::new()
        .num_threads(workers)
        .build()
        .expect("a worker pool")
}

fn ms(d: Duration) -> f64 {
    (d.as_secs_f64() * 1e6).round() / 1e3
}

fn us(d: Duration) -> f64 {
    (d.as_secs_f64() * 1e9).round() / 1e3
}

// The hash the tests' products record writes: of the value's debug text.
fn text_hash(value: &impl std::fmt::Debug) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    format!("{value:?}").hash(&mut hasher);
    hasher.finish()
}

// Least, median, 95th percentile and greatest of `times`, in microseconds.
fn spread(times: &mut [Duration]) -> serde_json::Value {
    times.sort_unstable();
    let at = |percent: usize| us(times[(times.len() - 1) * percent / 100]);
    serde_json::json!({"least": at(0), "median": at(50), "p95": at(95), "worst": at(100)})
}

fn median(times: &mut [Duration]) -> Duration {
    times.sort_unstable();
    times[(times.len() - 1) / 2]
}

// The median time in microseconds of a copy of `value` alone, and of the copy with its drop.
fn copy_times<T: Clone>(value: &T) -> serde_json::Value {
    let (mut copies, mut both) = (Vec::new(), Vec::new());
    for _ in 0..50 {
        let started = Instant::now();
        let copy = black_box(value.clone());
        copies.push(started.elapsed());
        drop(copy);
        both.push(started.elapsed());
    }
    serde_json::json!({"copy": us(median(&mut copies)), "copy_and_drop": us(median(&mut both))})
}

// What building one background cost, each step once: setup, never part of the block work.
#[derive(Default)]
struct Setup {
    lay_out: Duration,
    roadbed: Duration,
    store: Duration,
    edit: Duration,
    blocks: usize,
    // the chain vertices the store's first update walked: every chain of the background
    chain_vertices: u64,
}

// One background with its roadbed and store, and the same graph with the street drawn.
struct Cycle {
    before: RegionGraph,
    after: RegionGraph,
    roadbed: RoadbedSystem,
    store: BlockStore,
    world: WorldFrame,
    restore: Option<RoadbedRestore>,
    setup: Setup,
}

impl Cycle {
    // The background `graph` laid out and compiled from nothing, its store made from nothing,
    // and the street drawn at `edge` in a copy of its records. `None` when the road is gone
    // from this background or the street cannot be drawn there.
    fn new(
        mut graph: RegionGraph,
        world: WorldFrame,
        street: CityStreet,
        edge: usize,
    ) -> Option<Cycle> {
        if graph.get_edge(edge).is_none_or(|e| e.deleted) {
            return None;
        }
        let mut setup = Setup::default();
        let started = Instant::now();
        lay_out(&mut graph);
        setup.lay_out = started.elapsed();
        let started = Instant::now();
        let mut roadbed = RoadbedSystem::new(512.0);
        roadbed.compile_dirty(&graph);
        setup.roadbed = started.elapsed();
        let started = Instant::now();
        let mut store = BlockStore::new(world);
        store.note_rebuilt(&graph, &roadbed.take_rebuilt_owners());
        let first = store.update(&graph, &roadbed);
        setup.store = started.elapsed();
        setup.chain_vertices = first.vertices_traced;
        setup.blocks = store.road_blocks().blocks.len();
        let started = Instant::now();
        let mut after = graph.clone();
        street.draw(&mut after, edge)?;
        lay_out(&mut after);
        setup.edit = started.elapsed();
        Some(Cycle {
            before: graph,
            after,
            roadbed,
            store,
            world,
            restore: None,
            setup,
        })
    }

    // The roadbed's half of the edit, as a commit makes it.
    fn draw(&mut self) {
        let restore = commit_roads(&self.before, &self.after, &mut self.roadbed);
        self.restore = Some(restore);
    }

    // The roadbed's half of the undo: the replaced pieces swapped back.
    fn undo(&mut self) {
        let restore = self.restore.take().expect("a street to undo");
        self.roadbed.restore(&restore);
    }

    // The graph the roadbed is compiled from now.
    fn graph(&self) -> &RegionGraph {
        match self.restore {
            Some(_) => &self.after,
            None => &self.before,
        }
    }

    // Tells the store what the roadbed rebuilt since it was last asked.
    fn tell(&mut self) {
        let rebuilt = self.roadbed.take_rebuilt_owners();
        assert!(!rebuilt.all, "an edit rebuilds its own pieces only");
        let graph = match self.restore {
            Some(_) => &self.after,
            None => &self.before,
        };
        self.store.note_rebuilt(graph, &rebuilt);
    }

    // The block work: the store brought up to date with the roadbed.
    fn update(&mut self) -> StoreCounters {
        let graph = match self.restore {
            Some(_) => &self.after,
            None => &self.before,
        };
        self.store.update(graph, &self.roadbed)
    }

    fn blocks_from_nothing(&self) -> RoadBlocks {
        blocks_from_roads(self.graph(), &self.roadbed, &self.world)
    }

    fn closed(&self) -> usize {
        let blocks = self.store.road_blocks().blocks;
        blocks
            .iter()
            .filter(|b| b.land == BlockLand::Closed)
            .count()
    }
}

// The three backgrounds of `street` at the first road of its list where the edit is what it
// should be on all three, as the store's ignored city records choose it: a street through a
// block adds one closed block and makes no cell of large land; a street out of the edge makes
// a cell again, and nothing from nothing. Returns the road, the cycles (half, whole, double;
// each with the street undone again) and the counters of the edit.
fn cycles(city: &CityRoads, street: CityStreet) -> (usize, Vec<Cycle>, StoreCounters) {
    let (world, shift) = wide_world(city.world);
    let tries = match street {
        CityStreet::Through => 24,
        CityStreet::Out => 48,
    };
    for edge in street.candidates(&city.graph).into_iter().take(tries) {
        let mut found = Vec::new();
        let mut counts = Vec::new();
        for scale in 0..3 {
            let graph = city_variant(&city.graph, scale, shift);
            let Some(mut cycle) = Cycle::new(graph, world, street, edge) else {
                break;
            };
            let closed = cycle.closed();
            cycle.draw();
            cycle.tell();
            let did = cycle.update();
            let fits = match street {
                CityStreet::Through => cycle.closed() == closed + 1 && did.cells_made == 0,
                CityStreet::Out => did.cells_made > 0 && did.full_rebuilds == 0,
            };
            cycle.undo();
            cycle.tell();
            cycle.update();
            if !fits {
                break;
            }
            found.push(cycle);
            counts.push(did);
        }
        if found.len() == 3 {
            assert!(
                counts[0] == counts[1] && counts[2] == counts[1],
                "the edit's counters differ between the backgrounds: {counts:?}"
            );
            return (edge, found, counts[1]);
        }
    }
    panic!("no road of the city takes the street on all three backgrounds");
}

// The times of `samples` cycles per background, the backgrounds taking turns: per background
// the roadbed's half of the edit, the block work after it, and the block work after the undo.
// Each update's counters must be `want`'s (the undo's are only kept equal to its first).
fn sample(cycles: &mut [Cycle], samples: usize, want: StoreCounters) -> Vec<[Vec<Duration>; 3]> {
    let mut times: Vec<[Vec<Duration>; 3]> = cycles.iter().map(|_| Default::default()).collect();
    let mut undone: Option<StoreCounters> = None;
    for round in 0..WARM_UP + samples {
        for (at, cycle) in cycles.iter_mut().enumerate() {
            let started = Instant::now();
            cycle.draw();
            cycle.tell();
            let roads = started.elapsed();
            let started = Instant::now();
            let did = black_box(cycle.update());
            let work = started.elapsed();
            assert_eq!(did, want, "a sample did other work than the first");
            cycle.undo();
            cycle.tell();
            let started = Instant::now();
            let back = cycle.update();
            let undo = started.elapsed();
            assert_eq!(*undone.get_or_insert(back), back, "an undo did other work");
            if round >= WARM_UP {
                times[at][0].push(roads);
                times[at][1].push(work);
                times[at][2].push(undo);
            }
        }
    }
    times
}

// The heap bytes and the size of a block: what a copy of it has to write.
fn block_bytes(block: &RoadBlock) -> usize {
    let input = &block.input;
    std::mem::size_of::<RoadBlock>()
        + input.outline.len() * std::mem::size_of::<Point>()
        + input.edge_kind.len() * std::mem::size_of::<EdgeKind>()
        + input.edge_side.len() * std::mem::size_of::<u32>()
        + input.sides.len() * std::mem::size_of::<StreetSide>()
}

// A block without its keys: the land, the place, the outline, the kinds and the sides' runs.
fn without_keys(block: &RoadBlock) -> RoadBlock {
    let mut block = block.clone();
    block.input.key = 0;
    for side in &mut block.input.sides {
        side.start_key = 0;
        side.end_key = 0;
    }
    // the frontage names road edges by graph id, which a background numbers its own way
    block.frontage.clear();
    block
}

// The record of section 3.12.
fn record(samples: usize) {
    let city = city_roads();
    let (world, shift) = wide_world(city.world);
    let live = |graph: &RegionGraph| graph.edges().iter().filter(|e| !e.deleted).count();

    // Setup, each step once per background, and the copies a job would take.
    for (street_name, street) in STREETS {
        let (edge, mut found, counters) = pool(1).install(|| cycles(&city, street));
        for (name, cycle) in BACKGROUNDS.iter().zip(&found) {
            // the copies a job could take: the copy alone, then the copy and its drop
            let graph_copy = copy_times(&cycle.before);
            let roadbed_copy = copy_times(&cycle.roadbed);
            let store_copy = copy_times(&cycle.store);
            let s = &cycle.setup;
            let vertices: usize = (cycle.store.road_blocks().blocks.iter())
                .map(|b| b.input.outline.len())
                .sum();
            println!(
                "PARCEL06_B5_SETUP {}",
                serde_json::json!({
                    "street": street_name, "background": name, "edge": edge,
                    "roads": live(&cycle.before), "blocks": s.blocks,
                    "outline_vertices": vertices, "entries": cycle.store.entries(),
                    "lay_out_ms": ms(s.lay_out), "roadbed_from_nothing_ms": ms(s.roadbed),
                    "store_from_nothing_ms": ms(s.store), "edit_and_lay_out_ms": ms(s.edit),
                    "chain_vertices": s.chain_vertices,
                    "graph_copy_us": graph_copy, "roadbed_copy_us": roadbed_copy,
                    "store_copy_us": store_copy,
                })
            );
        }

        // Cost follows the edit: the block work on one worker and on eight.
        for workers in [1, 8] {
            let pool = pool(workers);
            let mut times = pool.install(|| sample(&mut found, samples, counters));
            let mut medians = Vec::new();
            for (name, times) in BACKGROUNDS.iter().zip(&mut times) {
                medians.push(median(&mut times[1]));
                println!(
                    "PARCEL06_B5_LOCAL {}",
                    serde_json::json!({
                        "street": street_name, "background": name, "workers": workers,
                        "edge": edge, "samples": times[1].len(),
                        "counters": format!("{counters:?}"),
                        "block_work_us": spread(&mut times[1]),
                        "undo_block_work_us": spread(&mut times[2]),
                        "roadbed_commit_us": spread(&mut times[0]),
                    })
                );
            }
            let least = medians.iter().min().expect("three backgrounds");
            let greatest = medians.iter().max().expect("three backgrounds");
            println!(
                "PARCEL06_B5_RATIO {}",
                serde_json::json!({
                    "street": street_name, "workers": workers,
                    "double_to_half": medians[2].as_secs_f64() / medians[0].as_secs_f64(),
                    "greatest_to_least": greatest.as_secs_f64() / least.as_secs_f64(),
                })
            );
        }

        // Products are local, and what an adoption has to put in place. The street is drawn
        // once more on each background and left in.
        let mut made_whole: Vec<RoadBlock> = Vec::new();
        let mut lines = Vec::new();
        for at in [1, 0, 2] {
            let cycle = &mut found[at];
            let back = cycle.store.road_blocks() == cycle.blocks_from_nothing();
            cycle.draw();
            cycle.tell();
            let did = cycle.update();
            assert_eq!(did, counters);
            let stored = cycle.store.road_blocks();
            let equal = stored == cycle.blocks_from_nothing();
            // the blocks of the entries made, in the pure function's order: the entries
            // themselves come in the order of their rings, which follows node ids
            let mut made: Vec<RoadBlock> = (cycle.store.last_made()).flatten().cloned().collect();
            made.sort_by(|a, b| {
                let place = |block: &RoadBlock| {
                    let first = block.input.outline[0];
                    (
                        [block.origin[0] + first[0], block.origin[1] + first[1]],
                        block.land,
                    )
                };
                (place(a).cmp(&place(b))).then_with(|| a.input.outline.cmp(&b.input.outline))
            });
            let entries = cycle.store.last_made().count();
            if at == 1 {
                made_whole = made.clone();
            }
            let same_bytes = made == made_whole;
            let bare = |blocks: &[RoadBlock]| blocks.iter().map(without_keys).collect::<Vec<_>>();
            let same_outlines = bare(&made) == bare(&made_whole);
            // the time to copy the entries made: what an adoption costs at least
            let mut copies: Vec<Duration> = (0..2000)
                .map(|_| {
                    let started = Instant::now();
                    let copy: Vec<Vec<RoadBlock>> =
                        cycle.store.last_made().map(<[RoadBlock]>::to_vec).collect();
                    let took = started.elapsed();
                    black_box(copy);
                    took
                })
                .collect();
            lines.push((
                at,
                serde_json::json!({
                    "street": street_name, "background": BACKGROUNDS[at],
                    "store_equals_from_nothing_before": back,
                    "store_equals_from_nothing_after": equal,
                    "blocks_after": stored.blocks.len(), "defects_after": stored.defects.len(),
                    "list_hash_after": format!("{:016x}", text_hash(&stored)),
                    "entries_made": entries, "blocks_made": made.len(),
                    "bytes_made": made.iter().map(block_bytes).sum::<usize>(),
                    "made_hash": format!("{:016x}", text_hash(&made)),
                    "made_hash_without_keys": format!("{:016x}", text_hash(&bare(&made))),
                    "made_same_bytes_as_whole": same_bytes,
                    "made_same_without_keys_as_whole": same_outlines,
                    "copy_of_made_us": spread(&mut copies),
                }),
            ));
        }
        lines.sort_by_key(|line| line.0);
        for (_, line) in lines {
            println!("PARCEL06_B5_PRODUCTS {line}");
        }

        // The double city with the copy added after the edit: the street's nodes and roads
        // then have the ids they have in the whole city, and the neighbourhood's keys with them.
        let mut graph = city.graph.clone();
        street
            .draw(&mut graph, edge)
            .expect("the street of the record");
        let offset = graph.node_count() as u32;
        for node in city.graph.nodes() {
            let mut pos = node.pos;
            pos.x += shift;
            graph.add_node(pos, node.node_type);
        }
        for road in city.graph.edges().iter().filter(|e| !e.deleted) {
            let mut copy = road.clone();
            copy.start_node += offset;
            copy.end_node += offset;
            for p in (copy.geometry.iter_mut()).chain(copy.physical_geometry.iter_mut()) {
                p.x += shift;
            }
            graph.add_edge(copy);
        }
        lay_out(&mut graph);
        let mut roadbed = RoadbedSystem::new(512.0);
        roadbed.compile_dirty(&graph);
        let blocks = blocks_from_roads(&graph, &roadbed, &world);
        let found_all = made_whole.iter().all(|b| blocks.blocks.contains(b));
        println!(
            "PARCEL06_B5_PRODUCTS {}",
            serde_json::json!({
                "street": street_name, "background": "double, the copy added after the edit",
                "blocks": blocks.blocks.len(),
                "every_block_made_in_whole_found_byte_for_byte": found_all,
            })
        );
    }

    // A whole city from nothing: blocks, the store, and every block cut by each profile.
    lay_out_and_time_from_nothing(&city);
}

// The whole city from nothing on one worker and on eight: `blocks_from_roads`, the store's
// first update, and every block cut by the method of each profile (`Block::new` and
// `split_block`; no check). Times are the least and the median of nine runs.
fn lay_out_and_time_from_nothing(city: &CityRoads) {
    let mut graph = city.graph.clone();
    lay_out(&mut graph);
    let mut roadbed = RoadbedSystem::new(512.0);
    roadbed.compile_dirty(&graph);
    let rebuilt = roadbed.take_rebuilt_owners();
    let world = city.world;
    let runs = |run: &(dyn Fn() + Sync), pool: &rayon::ThreadPool| {
        let mut times: Vec<Duration> = (0..9)
            .map(|_| {
                let started = Instant::now();
                pool.install(run);
                started.elapsed()
            })
            .collect();
        times.sort_unstable();
        serde_json::json!({"least_ms": ms(times[0]), "median_ms": ms(times[4])})
    };
    let blocks = blocks_from_roads(&graph, &roadbed, &world);
    for workers in [1, 8] {
        let pool = pool(workers);
        let from_nothing = runs(
            &|| {
                black_box(blocks_from_roads(&graph, &roadbed, &world));
            },
            &pool,
        );
        let store = runs(
            &|| {
                let mut store = BlockStore::new(world);
                store.note_rebuilt(&graph, &rebuilt);
                store.update(&graph, &roadbed);
                black_box(store);
            },
            &pool,
        );
        println!(
            "PARCEL06_B5_NOTHING {}",
            serde_json::json!({
                "workers": workers, "blocks": blocks.blocks.len(),
                "defects": blocks.defects.len(),
                "list_hash": format!("{:016x}", text_hash(&blocks)),
                "blocks_from_roads": from_nothing, "store_first_update": store,
            })
        );
        for (name, profile) in PROFILES {
            let cut = || -> usize {
                (blocks.blocks.par_iter())
                    .map(|b| {
                        let block = Block::new(&b.input).expect("the split accepts the block");
                        split_block(&block, &profile).len()
                    })
                    .sum()
            };
            let parcels = pool.install(cut);
            let split = runs(
                &|| {
                    black_box(cut());
                },
                &pool,
            );
            println!(
                "PARCEL06_B5_NOTHING_SPLIT {}",
                serde_json::json!({
                    "workers": workers, "profile": name, "parcels": parcels, "split": split,
                })
            );
        }
    }
}

fn street_named(name: &str) -> CityStreet {
    (STREETS.iter().find(|s| s.0 == name))
        .expect("a street: through or out")
        .1
}

fn background_named(name: &str) -> usize {
    (BACKGROUNDS.iter().position(|b| *b == name)).expect("a background: half, whole or double")
}

// `passes` passes of `mode` on one worker (see the module's head).
fn run_passes(mode: &str, street: &str, background: &str, passes: usize) {
    let city = city_roads();
    let at = background_named(background);
    let street = street_named(street);
    pool(1).install(|| {
        let (edge, mut found, counters) = cycles(&city, street);
        let cycle = &mut found[at];
        let mut did = StoreCounters::default();
        for _ in 0..passes {
            match mode {
                "cycle" => {
                    cycle.draw();
                    cycle.tell();
                    did = cycle.update();
                    assert_eq!(did, counters);
                    cycle.undo();
                    cycle.tell();
                    cycle.update();
                }
                "roads" => {
                    cycle.draw();
                    black_box(cycle.roadbed.take_rebuilt_owners());
                    cycle.undo();
                    black_box(cycle.roadbed.take_rebuilt_owners());
                }
                "draw" | "hold" => {
                    let mut copy = cycle.store.clone();
                    cycle.draw();
                    let rebuilt = cycle.roadbed.take_rebuilt_owners();
                    if mode == "draw" {
                        copy.note_rebuilt(&cycle.after, &rebuilt);
                        did = copy.update(&cycle.after, &cycle.roadbed);
                        assert_eq!(did, counters);
                    }
                    black_box(copy);
                    cycle.undo();
                    black_box(cycle.roadbed.take_rebuilt_owners());
                }
                "idle" => {
                    did = cycle.update();
                    assert_eq!(did, StoreCounters::default());
                }
                _ => panic!("a mode: cycle, roads, draw, hold or idle"),
            }
        }
        println!("{mode} {background}: edge {edge}, {passes} passes, last {did:?}");
    });
}

// Builds the roads and roadbed of a background, and with `store` its store, and leaves them
// standing.
fn hold_heap(stage: &str, background: &str) {
    let city = city_roads();
    let (world, shift) = wide_world(city.world);
    let mut graph = city_variant(&city.graph, background_named(background) as u32, shift);
    drop(city);
    pool(1).install(|| {
        lay_out(&mut graph);
        let mut roadbed = RoadbedSystem::new(512.0);
        roadbed.compile_dirty(&graph);
        let rebuilt = roadbed.take_rebuilt_owners();
        match stage {
            "roads" => println!("roads {background}"),
            "store" => {
                let mut store = BlockStore::new(world);
                store.note_rebuilt(&graph, &rebuilt);
                let first = store.update(&graph, &roadbed);
                let blocks = store.road_blocks().blocks;
                let vertices: usize = blocks.iter().map(|b| b.input.outline.len()).sum();
                println!(
                    "store {background}: {} blocks, {vertices} outline vertices, {} chain \
                     vertices, entries {:?}",
                    blocks.len(),
                    first.vertices_traced,
                    store.entries()
                );
                drop(blocks);
                std::mem::forget(store);
            }
            _ => panic!("a stage: roads or store"),
        }
        std::mem::forget(roadbed);
    });
    std::mem::forget(graph);
}

// The whole city's blocks from nothing, written as the tests' products record writes them.
fn city_record(file: &str, laid: bool) {
    let city = city_roads();
    let mut graph = city.graph.clone();
    if laid {
        lay_out(&mut graph);
    }
    let mut roadbed = RoadbedSystem::new(512.0);
    roadbed.compile_dirty(&graph);
    let blocks = pool(8).install(|| blocks_from_roads(&graph, &roadbed, &city.world));
    let mut lines = format!(
        "L worker blocks={} defects={} {:016x}\n",
        blocks.blocks.len(),
        blocks.defects.len(),
        text_hash(&blocks)
    );
    for block in &blocks.blocks {
        let first = block.input.outline.first().copied().unwrap_or([0, 0]);
        let at = [block.origin[0] + first[0], block.origin[1] + first[1]];
        let hashed = text_hash(block);
        lines.push_str(&format!("B worker {hashed:016x} {:?} {at:?}\n", block.land));
    }
    std::fs::write(file, lines).expect("the record's file");
    println!("{} blocks written to {file}", blocks.blocks.len());
}

fn edit_benchmark(c: &mut Criterion) {
    let city = city_roads();
    let pool = pool(1);
    let mut group = c.benchmark_group("blocks_edit");
    for (street_name, street) in STREETS {
        let (_, mut found, counters) = pool.install(|| cycles(&city, street));
        for (name, cycle) in BACKGROUNDS.iter().zip(&mut found) {
            group.bench_function(BenchmarkId::new(street_name, name), |bencher| {
                bencher.iter_custom(|iterations| {
                    pool.install(|| {
                        let mut timed = Duration::ZERO;
                        for _ in 0..iterations {
                            cycle.draw();
                            cycle.tell();
                            let started = Instant::now();
                            let did = black_box(cycle.update());
                            timed += started.elapsed();
                            assert_eq!(did, counters);
                            cycle.undo();
                            cycle.tell();
                            cycle.update();
                        }
                        timed
                    })
                })
            });
        }
    }
    group.finish();

    let mut graph = city.graph.clone();
    lay_out(&mut graph);
    let mut roadbed = RoadbedSystem::new(512.0);
    roadbed.compile_dirty(&graph);
    let mut group = c.benchmark_group("blocks_from_nothing");
    group.sample_size(20);
    group.bench_function("whole_one_worker", |bencher| {
        bencher.iter(|| pool.install(|| blocks_from_roads(&graph, &roadbed, &city.world)))
    });
    group.finish();
}

criterion_group!(benches, edit_benchmark);

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let after = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .map(|at| &args[at + 1..])
    };
    if let Some(rest) = after("--prepare") {
        let residents = rest.first().and_then(|n| n.parse().ok()).unwrap_or(30_000);
        let path = city_file().expect("PARCEL_BLOCKS_CITY names the file to write");
        let city = CityRoads::build(residents);
        city.write(&path).expect("the file of city roads written");
        let read = CityRoads::read(&path).expect("the file of city roads read");
        assert!(
            city.same_records(&read),
            "the file gives the city's records back"
        );
        println!(
            "{} nodes and {} roads of the {residents} city written to {}",
            read.graph.node_count(),
            read.graph.edge_count(),
            path.display()
        );
        return;
    }
    if let Some(rest) = after("--record") {
        record(rest.first().and_then(|n| n.parse().ok()).unwrap_or(SAMPLES));
        return;
    }
    if let Some(rest) = after("--passes") {
        let [mode, street, background, passes] = rest else {
            panic!("--passes MODE STREET BACKGROUND N");
        };
        run_passes(
            mode,
            street,
            background,
            passes.parse().expect("a count of passes"),
        );
        return;
    }
    if let Some(rest) = after("--heap") {
        let [stage, background] = rest else {
            panic!("--heap STAGE BACKGROUND");
        };
        hold_heap(stage, background);
        return;
    }
    if let Some(rest) = after("--city-record") {
        let file = rest.first().expect("--city-record FILE [laid]");
        city_record(file, rest.get(1).is_some_and(|a| a == "laid"));
        return;
    }
    // The harness's list and smoke test do not build the city: only a real run, or a run that
    // is given the file of its roads, measures.
    let light =
        args.iter().any(|a| a == "--list" || a == "--test") || !args.iter().any(|a| a == "--bench");
    if light && city_file().is_none() {
        println!("parcel_blocks: skipped (set PARCEL_BLOCKS_CITY, or run with --bench)");
        return;
    }
    benches();
    Criterion::default().configure_from_args().final_summary();
}
