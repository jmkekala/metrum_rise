// SPDX-License-Identifier: GPL-3.0-or-later

//! The book's free-parcel cache on frontage lines (`PARCEL-06` round W2, `PARCEL-09` round F2,
//! `docs/parcels.md` sections 19.4, 20.2 and 20.8): against cuts from nothing, with the zoned-land
//! raster against one written from nothing, after a mixed list of more than a hundred steps made
//! through the game's own paths (line steps, their undo and redo, road edits, built parcels
//! added and released; bars F2-2 and F2-4); line steps undone and redone exactly, roads that
//! write no line (F2-3); the same cache whatever the adoptions and the workers (W2-6); its cost
//! by counters in towns of three lengths (F2-5); and the release record on the benchmark city.

use crate::simulation::parcels::rect::RectRule;
use super::free::FreeBlock;
use super::*;
use crate::nodes::sim::core::{RoadCommitRequest, SimCore};
use crate::simulation::economy::city_books::CityTreasury;
use crate::simulation::core::config::WorldConfig;
use crate::simulation::network::graph::{RegionGraph, RoadParking};
use crate::simulation::network::road_edit::RoadProfile;
use crate::simulation::network::road_types::RoadAttributes;
use crate::simulation::network::roadbed::RoadbedSystem;
use crate::simulation::network::roadbed::fixtures::{finalize, point, road_edge};
use crate::simulation::network::types::NodeType;
use crate::simulation::parcels::blocks::bench::{commit_roads, lay_out, split};
use crate::simulation::parcels::blocks::{RoadBlock, blocks_from_roads};
use crate::simulation::parcels::check::check_parcels;
use crate::simulation::parcels::frontage::{Cut, LineValue, MatchCounters};
use crate::simulation::parcels::joined::PlotRequest;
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
    grid_city_of(1024.0)
}

// The same grid at the middle of a flat world of `world_m` metres (round PF3: far cells that
// only a window of the whole world reads).
pub(crate) fn grid_city_of(world_m: f32) -> SimCore {
    let mut core = SimCore {
        treasury: CityTreasury::new(1.0e9),
        ..SimCore::new(WorldConfig::new(world_m, world_m, 40.0, 10.0))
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
    core.adopt_book_and_seal_take();
    core
}

pub(crate) fn commit(core: &mut SimCore, from: (f32, f32), to: (f32, f32)) {
    let rejection = try_commit(core, from, to);
    assert!(rejection.is_none(), "{}", rejection.unwrap_or_default());
}

// A road from `from` to `to` committed through the road tool's commit; the rejection, if any.
pub(crate) fn try_commit(core: &mut SimCore, from: (f32, f32), to: (f32, f32)) -> Option<String> {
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
    (!outcome.committed).then(|| outcome.rejection.to_string())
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

// The key of the block that holds the world point `(x, z)` in metres: the block that can hold
// parcels there (a closed block, or a zoned block of open land, section 20.32), else the
// store's block of large land (unzoned open land, the tool's curb).
pub(crate) fn block_at(core: &SimCore, x: f32, z: f32) -> u64 {
    let p = [(x * 1000.0) as i64, (z * 1000.0) as i64];
    if let Some((key, _)) = core.parcels.block_at(p) {
        return key;
    }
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

// Metres to world millimetres, as the game's bridge rounds a point.
fn mm((x, z): (f32, f32)) -> Point {
    [(x * 1000.0) as i64, (z * 1000.0) as i64]
}

// One line step through the game's path: the stretch of the street side nearest `from` (in the
// block holding it), from `from`'s place on it to `to`'s, zoned `value`. False when no block
// holds `from` (a road was drawn there) or the stretch has no length.
pub(crate) fn zone(core: &mut SimCore, value: LineValue, from: (f32, f32), to: (f32, f32)) -> bool {
    match core.zone_stretch(mm(from), mm(to), value) {
        Some(result) => {
            result.expect("the game's own stretch is a valid line");
            true
        }
        None => false,
    }
}

// The block gesture with `value` at `(x, z)`: every street side of the block holding the point
// but its runs kept empty, one line step.
pub(crate) fn fill(core: &mut SimCore, value: LineValue, x: f32, z: f32) {
    let done = core.zone_block_at(mm((x, z)), value);
    assert!(
        matches!(done, Some(Ok(_))),
        "a block holds ({x}, {z}): {done:?}"
    );
}

// One line step that zones the frontage of built parcel `id` (its edges on its block's street
// edges, each run of them one line along the curb) with `value`: the land use read back for it is
// then `value`'s (section 20.3, step 3). The lines, empty when it has no frontage.
pub(crate) fn rezone_built(core: &mut SimCore, id: u64, value: LineValue) -> usize {
    core.adopt_book_and_seal_take();
    let polygon = core.parcels.built().get(id).expect("a built parcel").polygon.clone();
    rezone_land(core, &polygon, value)
}

// One line step that zones the frontage of the land `polygon` (world millimetres, a parcel's) as
// `rezone_built` does, whether a parcel stands there or not.
pub(crate) fn rezone_land(core: &mut SimCore, polygon: &[Point], value: LineValue) -> usize {
    core.adopt_book_and_seal_take();
    let book = &core.parcels;
    let key = book.blocks_of_built(polygon)[0];
    let block = book.block(key).unwrap();
    let whole = Block::new(&block.input).unwrap();
    let local: Vec<Point> = (polygon.iter())
        .map(|p| [p[0] - block.origin[0], p[1] - block.origin[1]])
        .collect();
    let mut flags = Vec::new();
    crate::simulation::parcels::check::frontage_flags(&whole, &local, &mut flags);
    let n = polygon.len();
    // runs of frontage edges, from an edge whose predecessor is no frontage
    let mut lines = Vec::new();
    for start in (0..n).filter(|&e| flags[e] && !flags[(e + n - 1) % n]) {
        let mut points = vec![polygon[start]];
        let mut e = start;
        while flags[e] && points.len() <= n {
            points.push(polygon[(e + 1) % n]);
            e = (e + 1) % n;
        }
        lines.push((value, points));
    }
    let count = lines.len();
    core.zone_lines(lines).expect("valid lines");
    count
}

// Adopts and compares the cache and the zoned-land raster with cuts from nothing on the live
// roads (bars W2-1, F2-2, F2-4).
pub(crate) fn check(core: &mut SimCore, name: &str) {
    core.adopt_book_and_seal_take();
    assert!(core.parcels.is_current(), "{name}: the book is current");
    let book = &core.parcels;
    let blocks = blocks_from_roads(
        &core.region_graph,
        &core.transit_network.roadbed,
        book.world(),
    );
    book.contents().check_free(&blocks, book.world());
}

// A built parcel from what `pick` takes of the zoned block at `(x, z)` (a polygon in the block's
// frame and its land use), as a placement records it: in world millimetres, with the block's
// release count. `None` when no zoned block lies there or `pick` takes nothing.
fn build_on(
    core: &mut SimCore,
    x: f32,
    z: f32,
    pick: impl Fn(u64, &FreeBlock) -> Option<(Vec<Point>, LandUse)>,
) -> Option<u64> {
    core.adopt_book_and_seal_take();
    let key = block_at(core, x, z);
    let book = &mut core.parcels;
    let (polygon, land_use) = pick(key, book.free_block(key)?)?;
    let polygon = book.to_world(key, &polygon)?;
    let build_generation = book.built().releases(key);
    Some(book.add_built(BuiltRecord {
        polygon,
        land_use,
        build_generation,
    }))
}

// The first free parcel of an entry with a land use, as `build_on` takes it.
fn first_zoned(_: u64, e: &FreeBlock) -> Option<(Vec<Point>, LandUse)> {
    let i = (0..e.cut.free as usize).find(|&i| e.cut.land_use[i].is_some())?;
    Some((e.cut.parcels[i].polygon.clone(), e.cut.land_use[i]?))
}

// The centres of the grid city's nine blocks.
const BLOCKS: [(f32, f32); 9] = [
    (-100.0, -100.0),
    (0.0, -100.0),
    (100.0, -100.0),
    (-100.0, 0.0),
    (0.0, 0.0),
    (100.0, 0.0),
    (-100.0, 100.0),
    (0.0, 100.0),
    (100.0, 100.0),
];

// A stretch along side `side` (0 south, 1 east, 2 north, 3 west) of the grid block centred at
// `c`: 40 m from the centre (inside the block, 5 m from that side's curb), from `a` to `b` times
// 35 m along it from the middle.
fn stretch(c: (f32, f32), side: usize, a: f32, b: f32) -> ((f32, f32), (f32, f32)) {
    let at = |t: f32| match side % 4 {
        0 => (c.0 + 35.0 * t, c.1 - 40.0),
        1 => (c.0 + 40.0, c.1 + 35.0 * t),
        2 => (c.0 + 35.0 * t, c.1 + 40.0),
        _ => (c.0 - 40.0, c.1 + 35.0 * t),
    };
    (at(a), at(b))
}

// What the mixed list keeps between steps: built parcels standing, and released ones with
// their records and the blocks they were released from.
#[derive(Default)]
struct Mixed {
    built: Vec<u64>,
    released: Vec<(u64, BuiltRecord)>,
}

// The number of steps of the mixed list (bar F2-2: at least a hundred).
const STEPS: usize = 120;

// Step `r` of the mixed list, in a cycle of twelve kinds over ten rounds: lines drawn, rezoned
// within and across cuts, kept empty, erased, block gestures, undo and redo of line steps,
// streets drawn through blocks (splits), removed, drawn again in place and undone, a grid street
// removed and drawn again, built parcels added, released and put back. Returns the step's name.
fn mixed_step(core: &mut SimCore, r: usize, state: &mut Mixed) -> String {
    let (q, kind) = (r / 12, r % 12);
    let uses = LandUse::ALL;
    let land = |k: usize| LineValue::Land(uses[k % uses.len()]);
    let ((from, to), name) = match kind {
        0 => (stretch(BLOCKS[(q * 4) % 9], q % 4, -0.9, 0.9), "a side zoned"),
        1 => (stretch(BLOCKS[(q * 4) % 9], q % 4, -0.3, 0.6), "part of it rezoned"),
        4 => (stretch(BLOCKS[(q * 4 + 1) % 9], q + 1, 0.2, 0.8), "a part kept empty"),
        8 => (stretch(BLOCKS[(q * 4) % 9], q % 4, -0.6, 0.1), "a part erased"),
        _ => (((0.0, 0.0), (0.0, 0.0)), ""),
    };
    match kind {
        0 | 1 | 4 | 8 => {
            let value = match kind {
                0 => land(q),
                1 => land(q + 4 + (q % 2)),
                4 => LineValue::KeepEmpty,
                _ => LineValue::Erase,
            };
            let done = zone(core, value, from, to);
            format!("{r}: {name} with {value:?} ({done})")
        }
        2 => format!("{r}: undo ({})", undo(core)),
        3 => format!("{r}: redo ({})", core.redo_terrain_action_internal()),
        5 => {
            let c = BLOCKS[(q * 4 + 1) % 9];
            fill(core, land(q + 2), c.0 + 20.0, c.1 + 20.0);
            format!("{r}: a block gesture with {:?}", land(q + 2))
        }
        6 => {
            let c = BLOCKS[(q * 4 + 1) % 9];
            let id = build_on(core, c.0 + 20.0, c.1 + 20.0, first_zoned);
            state.built.extend(id);
            format!("{r}: a built parcel added ({id:?})")
        }
        7 => {
            let c = BLOCKS[(2 + 3 * (q / 4)) % 9];
            let (a, b) = ((c.0, c.1 - 50.0), (c.0, c.1 + 50.0));
            match q % 4 {
                0 => {
                    commit(core, a, b);
                    format!("{r}: a street through block {c:?}")
                }
                1 => {
                    let edge = edge_between(core, a, b);
                    assert!(core.bulldoze_road_edge_for_test(edge));
                    core.finalize_network_render_products();
                    format!("{r}: that street removed")
                }
                2 => {
                    commit(core, a, b);
                    format!("{r}: that street drawn again in place")
                }
                _ => {
                    let c = BLOCKS[(3 * (q / 4)) % 9];
                    commit(core, (c.0, c.1 - 50.0), (c.0, c.1 + 50.0));
                    assert!(core.undo_action_internal());
                    core.finalize_network_render_products();
                    format!("{r}: a street through block {c:?} and its undo")
                }
            }
        }
        9 => {
            core.adopt_book_and_seal_take();
            if q % 2 == 0 && !state.built.is_empty() {
                let id = state.built.remove(0);
                let record = core.parcels.release_built(id).expect("a built parcel stands");
                state.released.push((id, record));
                format!("{r}: built parcel {id} released")
            } else if let Some((id, record)) = state.released.pop() {
                core.parcels.restore_built(id, record, None, None);
                state.built.push(id);
                format!("{r}: built parcel {id} put back")
            } else {
                format!("{r}: no built parcel to release")
            }
        }
        10 => {
            let (a, b) = ((-50.0, -150.0), (-50.0, -50.0));
            let edge = edge_between(core, a, b);
            assert!(core.bulldoze_road_edge_for_test(edge));
            core.finalize_network_render_products();
            if q % 2 == 0 {
                format!("{r}: a grid street removed")
            } else {
                commit(core, a, b);
                format!("{r}: a grid street removed and drawn again in place")
            }
        }
        // the removal undone, or the redraw and the removal undone
        _ if q % 2 == 0 => format!("{r}: undo ({})", undo(core)),
        _ => format!("{r}: undo twice ({}, {})", undo(core), undo(core)),
    }
}

// The game's undo, then the publication the next frame makes (a road edit's undo tells the book
// there).
fn undo(core: &mut SimCore) -> bool {
    let done = core.undo_action_internal();
    core.finalize_network_render_products();
    done
}

// Runs the mixed list; `after` is called after every step. Returns the cache's entries, the
// lines' hash and the raster's hash at the end.
fn run(
    core: &mut SimCore,
    mut after: impl FnMut(&mut SimCore, usize, &str),
) -> (BTreeMap<u64, FreeBlock>, u64, u64) {
    let mut state = Mixed::default();
    for r in 0..STEPS {
        let name = mixed_step(core, r, &mut state);
        after(core, r, &name);
    }
    core.adopt_book_and_seal_take();
    let book = &core.parcels;
    (
        book.contents().free.blocks().clone(),
        book.lines().hash(),
        book.raster().hash(),
    )
}

// F2-2 and F2-4: after every step of the mixed list the cache equals cuts from nothing on the
// live roads and the zoned-land raster one written from nothing; in debug test builds the same
// check also runs inside every update, job and line step.
#[test]
fn the_cache_follows_lines_roads_and_built_parcels_in_the_game() {
    let mut core = grid_city();
    let (mut zoned, mut multi) = (0, 0);
    let (entries, _, _) = run(&mut core, |core, _, name| {
        check(core, name);
        let blocks = core.parcels.contents().free.blocks();
        zoned = zoned.max(blocks.len());
        multi += blocks.values().filter(|e| e.cut.cuts.len() > 1).count();
    });
    assert!(zoned >= 5, "{zoned} zoned blocks at most");
    assert!(multi >= 1, "some block held two cuts");
    assert!(!entries.is_empty());
    let counters = core.parcels.free_counters();
    assert!(counters.kept >= 1, "{counters:?}");
    assert!(counters.cuts >= 30, "{counters:?}");
    assert!(counters.dropped >= 1, "{counters:?}");
    assert!(!core.parcels.built().is_empty());
}

// W2-6 on lines: the same list adopted at once on one worker, adopted late (every job sleeps
// first, the next step's own adoption takes it) on eight, and with the road edits of the first
// two rounds piled up (held, then read by one update) on eight gives the same cache, lines and
// raster.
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
            run(&mut core, |core, r, _| {
                if adopted == 0 {
                    core.adopt_book_and_seal_take();
                }
                if adopted == 2 && r == 6 {
                    core.adopt_book_and_seal_take();
                    core.parcels.hooks.hold = true;
                }
                if adopted == 2 && r == 22 {
                    let (graph, roadbed) = (&core.region_graph, &core.transit_network.roadbed);
                    core.parcels.let_go(graph, roadbed);
                }
            })
        })
    };
    let caches: Vec<_> = std::thread::scope(|scope| {
        let runs: Vec<_> = [(0, 1), (1, 8), (2, 8)]
            .into_iter()
            .map(|(adopted, workers)| scope.spawn(move || final_cache(adopted, workers)))
            .collect();
        runs.into_iter()
            .map(|run| run.join().expect("a run"))
            .collect()
    });
    assert!(!caches[0].0.is_empty());
    assert!(caches[1] == caches[0], "adopted late on eight workers");
    assert!(caches[2] == caches[0], "piled up on eight workers");
}

// Every free parcel of the zoned blocks in world millimetres with its land use: the cache as
// the ground shows it, whatever the blocks' keys.
fn ground_parcels(core: &mut SimCore) -> Vec<(Vec<Point>, Option<LandUse>)> {
    core.adopt_book_and_seal_take();
    let book = &core.parcels;
    let mut out: Vec<_> = (book.painted_blocks())
        .flat_map(|(key, e)| {
            (e.free_parcels().iter().zip(&e.cut.land_use))
                .map(move |(p, u)| (book.to_world(key, &p.polygon).unwrap(), *u))
        })
        .collect();
    out.sort();
    out
}

// The lines held, ids included, without the counter.
fn held(core: &SimCore) -> Vec<crate::simulation::parcels::frontage::FrontageLine> {
    core.parcels.lines().iter().cloned().collect()
}

// F2-3: undo and redo restore the lines exactly (ids included; the counter never goes back),
// the cache and the raster; a street rezoned over and over keeps one line; a road edit writes no
// line; a line under a removed road is kept and zones again when the road is drawn again.
#[test]
fn line_steps_undo_and_redo_exactly_and_roads_write_no_line() {
    let mut core = grid_city();
    let snap = |core: &mut SimCore| {
        core.adopt_book_and_seal_take();
        let b = &core.parcels;
        (held(core), b.contents().free.blocks().clone(), b.raster().hash())
    };
    let houses = LineValue::Land(LandUse::ResidentialLow);
    let (south, part) = (
        stretch((0.0, 0.0), 0, -0.9, 0.9),
        stretch((0.0, 0.0), 0, 0.1, 0.9),
    );
    let mut states = vec![snap(&mut core)];
    for value in [
        houses,
        LineValue::Land(LandUse::CommercialLow),
        LineValue::Land(LandUse::ResidentialMedium),
        LineValue::KeepEmpty,
        LineValue::Erase,
    ] {
        let (from, to) = if value == houses { south } else { part };
        assert!(zone(&mut core, value, from, to));
        check(&mut core, "a step");
        states.push(snap(&mut core));
    }
    assert_ne!(states[1].1, states[2].1, "the rezoning across cuts cut again");
    let counter = core.parcels.lines().next_id();
    let hash = core.parcels.lines().hash();
    for k in (0..states.len() - 1).rev() {
        assert!(core.undo_action_internal(), "undo to state {k}");
        assert!(snap(&mut core) == states[k], "undo to state {k}");
        assert_eq!(core.parcels.lines().next_id(), counter, "the counter stays");
    }
    for (k, state) in states.iter().enumerate().skip(1) {
        assert!(core.redo_terrain_action_internal(), "redo to state {k}");
        assert!(snap(&mut core) == *state, "redo to state {k}");
    }
    assert_eq!(core.parcels.lines().hash(), hash, "redone, the set hashes the same");

    // a stretch rezoned over and over keeps one line
    let north = stretch((100.0, 100.0), 2, -0.8, 0.8);
    for k in 0..6 {
        let value = LineValue::Land([LandUse::ResidentialLow, LandUse::IndustrialLow][k % 2]);
        assert!(zone(&mut core, value, north.0, north.1));
    }
    let on_north = |core: &SimCore| {
        (core.parcels.lines().iter())
            .filter(|l| l.points.iter().all(|p| p[1] > 120_000))
            .count()
    };
    assert_eq!(on_north(&core), 1, "one line on the stretch rezoned six times");
    check(&mut core, "rezoned over and over");

    // a road edit writes no line: a street through the zoned block, removed, and undone
    let (lines, parcels) = (core.parcels.lines().hash(), ground_parcels(&mut core));
    commit(&mut core, (0.0, -50.0), (0.0, 50.0));
    check(&mut core, "a street through the zoned block");
    assert_eq!(core.parcels.lines().hash(), lines, "a commit writes no line");
    assert_ne!(ground_parcels(&mut core), parcels, "the street cut the zoned side");
    assert!(core.undo_action_internal());
    core.finalize_network_render_products();
    check(&mut core, "the street undone");
    assert_eq!(core.parcels.lines().hash(), lines, "an undo writes no line");
    assert_eq!(ground_parcels(&mut core), parcels, "the undo gives the parcels back");

    // the zoned side's street removed: its line stays and zones nothing; drawn again: back
    let edge = edge_between(&core, (-50.0, -50.0), (50.0, -50.0));
    assert!(core.bulldoze_road_edge_for_test(edge));
    core.finalize_network_render_products();
    check(&mut core, "the zoned side's street removed");
    assert_eq!(core.parcels.lines().hash(), lines, "a removal writes no line");
    let without = ground_parcels(&mut core);
    assert!(without.len() < parcels.len(), "the stretch zones nothing");
    commit(&mut core, (-50.0, -50.0), (50.0, -50.0));
    check(&mut core, "the street drawn again");
    assert_eq!(core.parcels.lines().hash(), lines);
    assert_eq!(ground_parcels(&mut core), parcels, "zoned again, the same parcels");
}

// A joined plot of each method on lines: industry (the box split's trees, `plot_for`'s box
// path) and houses (the strips' part, a group of parcels on one side), each of its own cut in a
// block of two cuts, and built.
#[test]
fn joined_plots_come_from_their_own_cut_in_a_block_of_two() {
    let mut core = grid_city();
    let (s, e) = (stretch((0.0, 0.0), 0, -0.9, 0.9), stretch((0.0, 0.0), 1, -0.9, 0.9));
    assert!(zone(&mut core, LineValue::Land(LandUse::ResidentialLow), s.0, s.1));
    assert!(zone(&mut core, LineValue::Land(LandUse::IndustrialLow), e.0, e.1));
    check(&mut core, "two cuts");
    let key = block_at(&core, 0.0, 0.0);
    assert_eq!(core.parcels.free_block(key).unwrap().cut.cuts.len(), 2);
    for (land_use, request) in [
        (
            LandUse::IndustrialLow,
            PlotRequest {
                rect_width: 30_000,
                rect_depth: 30_000,
                area: 1_400_000_000,
                key: 7,
                rule: RectRule::Street,
            },
        ),
        (
            LandUse::ResidentialLow,
            PlotRequest {
                rect_width: 20_000,
                rect_depth: 15_000,
                area: 500_000_000,
                key: 3,
                rule: RectRule::Street,
            },
        ),
    ] {
        let plot = core.parcels.plot_for(key, &request, land_use).expect("a plot");
        let entry = core.parcels.free_block(key).unwrap();
        for &i in &plot.parcels {
            assert_eq!(entry.cut.land_use[i as usize], Some(land_use));
            assert_eq!(entry.cut.cut_of(i as usize), Some(Cut::of(land_use)));
        }
        let built = core.parcels.plot_to_build(key, &plot, land_use).expect("its record");
        assert_eq!(built.land_use, land_use);
        let id = build_on(&mut core, 0.0, 0.0, |_, _| Some((plot.polygon.clone(), land_use)));
        assert!(id.is_some());
        check(&mut core, "a joined plot built");
    }
}

// ---------------------------------------------------------------------------------------------
// Towns of three lengths (W2-2, F2-5).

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

// A town's book: its roads, the store from them, and every closed block east of x = -300 m (the
// world cells past the one the measured steps touch) zoned whole with houses when `zoned`, or as
// well the blocks of that cell beside the measured one when `near` too.
fn row_town_book(columns: u32, zoned: bool, near: bool) -> (RegionGraph, RoadbedSystem, ParcelBook) {
    let graph = row_town(columns);
    let mut roadbed = RoadbedSystem::new(512.0);
    roadbed.compile_dirty(&graph);
    let mut book = ParcelBook::from_roads(town_world(), &graph, &roadbed);
    let blocks: Vec<RoadBlock> = book.store().road_blocks().blocks;
    for column in 0..columns {
        let x = -850_000 + 100_000 * column as i64;
        let far = x > -300_000;
        if (zoned && far) || (near && !far && column != 1) {
            block_step(&mut book, &blocks, [x, 140_000], LandUse::ResidentialLow);
        }
    }
    (graph, roadbed, book)
}

// The block gesture with `land_use` on the block of `blocks` holding `at`, written in the book.
fn block_step(book: &mut ParcelBook, blocks: &[RoadBlock], at: Point, land_use: LandUse) {
    let block = (blocks.iter())
        .find(|b| {
            crate::simulation::parcels::paint::holds(
                &b.input.outline,
                [at[0] - b.origin[0], at[1] - b.origin[1]],
            )
        })
        .expect("a block holds the point");
    let lines = block_lines(block, book.lines(), &mut MatchCounters::default());
    let step = book.write_lines(lines.into_iter().map(|p| (LineValue::Land(land_use), p)).collect());
    assert!(!step.expect("valid lines").added.is_empty());
}

// What the cache did for one edit: blocks matched, lines read, blocks cut, blocks kept, and the
// keys cut.
fn did(book: &ParcelBook, before: &FreeCounters, cut_from: usize) -> ([u64; 4], Vec<u64>) {
    let now = book.free_counters();
    (
        [
            now.matching.blocks - before.matching.blocks,
            now.matching.lines - before.matching.lines,
            now.cuts - before.cuts,
            now.kept - before.kept,
        ],
        book.cut_log()[cut_from..].to_vec(),
    )
}

// F2-5 by counters: a stretch of the second block's south side zoned with houses, then rezoned
// with shops, reads and cuts the blocks of the world cell its line touches and no other; a
// street through the third block cuts the zoned blocks the store reports changed and no other;
// the same in a town twice and three times as long, and with the rest of the town zoned or bare;
// with nothing changed, nothing is matched or cut.
#[test]
fn a_line_step_costs_what_its_cells_hold_in_any_length_of_town() {
    let mut records = Vec::new();
    for (columns, zoned, near) in [
        (8, false, false),
        (16, false, false),
        (24, false, false),
        (24, true, false),
        (24, true, true),
    ] {
        let (mut graph, mut roadbed, mut book) = row_town_book(columns, zoned, near);
        let blocks: Vec<RoadBlock> = book.store().road_blocks().blocks;
        let refs: Vec<&RoadBlock> = blocks.iter().collect();
        let (from, to) = ([-790_000, 110_000], [-710_000, 110_000]);
        let (key, points) = stretch_line(&refs, from, to).expect("a stretch");

        let step = |book: &mut ParcelBook, land_use: LandUse| {
            let (before, at) = (book.free_counters(), book.cut_log().len());
            let written = book.write_lines(vec![(LineValue::Land(land_use), points.clone())]);
            written.expect("a valid line");
            did(book, &before, at)
        };
        let houses = step(&mut book, LandUse::ResidentialLow);
        assert_eq!(houses.1, [key], "the line cuts its block alone");
        let shops = step(&mut book, LandUse::CommercialLow);
        assert_eq!(shops.1, [key], "the rezoning cuts its block alone");
        assert_eq!(book.lines().iter().filter(|l| l.points == points).count(), 1);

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
        // the changed keys the store still offers are matched, the gone ones dropped
        let changed: Vec<u64> = book.store().changed_keys().to_vec();
        let offered = changed.iter().filter(|&&k| book.store().block(k).is_some()).count();
        assert_eq!(road.0[0] as usize, offered, "the street matches its changed blocks");
        assert!(road.1.iter().all(|k| changed.contains(k)), "and cuts no other");

        // nothing changed: nothing matched or cut
        let before = book.free_counters();
        book.update_in_place(&graph, &roadbed);
        assert_eq!(book.free_counters(), before, "idle is free");
        records.push((houses.0, shops.0, road.0));
    }
    // (blocks matched, lines read, blocks cut, blocks kept) of the houses' step, the shops' step
    // and the street
    eprintln!("F2-5 counters: {records:?}");
    for (k, name) in [(1, "twice as long"), (2, "three times as long"), (3, "the rest zoned")] {
        assert_eq!(records[k], records[0], "{name}");
    }
    // with the blocks of its cell zoned the step matches the same blocks, reads their lines too
    // and cuts its block alone
    let (near, bare) = (records[4], records[0]);
    assert_eq!((near.0[0], near.0[2], near.1[0], near.1[2]), (bare.0[0], 1, bare.1[0], 1));
}

// ---------------------------------------------------------------------------------------------
// The record on the benchmark city (W2-4, W2-5, F2-2, F2-5), in release.

// Both checks of the kernel on every cached cut: each part's parcels against the part with its
// cut's profile, the whole cut's against the block when it was given more than one part or a
// box split's. Returns the free parcels, the parts, the cuts given more than one part and the
// cuts with parcels outside the whole block. Meant for blocks of one cut; F1's guarantees for two
// cuts and built parcels are round F1b's.
pub(crate) fn check_cuts(book: &ParcelBook) -> [usize; 4] {
    let mut counts = [0; 4];
    for (key, entry) in book.contents().free.blocks() {
        let cut = &entry.cut;
        let free = cut.free as usize;
        counts[0] += free;
        counts[1] += cut.parts.len();
        for (r, part) in cut.parts.iter().enumerate() {
            let end = cut
                .parts
                .get(r + 1)
                .map_or(free, |next| next.first as usize);
            let parcels = &cut.parcels[part.first as usize..end];
            let v = check_parcels(&part.block, &part.cut.profile(), parcels);
            assert_eq!(v, Default::default(), "block {key:#x} part {r}");
            let polygons = parcels.iter().map(|p| &p.polygon[..]);
            let s = slab_check::check_block(part.block.outline(), polygons);
            assert!(s.is_clean(), "block {key:#x} part {r}: {s:?}");
        }
        if cut.parts.len() > 1 || cut.parts.first().is_some_and(|r| r.tree.is_some()) {
            let whole = Block::new(&book.block(*key).unwrap().input).unwrap();
            counts[2] += usize::from(cut.parts.len() > 1);
            let profile = cut.parts[0].cut.profile();
            let v = check_parcels(&whole, &profile, &cut.parcels);
            counts[3] += usize::from(v != Default::default());
        }
    }
    counts
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

// The median and worst of `v`.
fn median(v: &mut [f64]) -> (f64, f64) {
    v.sort_by(f64::total_cmp);
    (v[v.len() / 2], v[v.len() - 1])
}

// The record on the benchmark city (its roads read from the file `PARCEL_CITY_ROADS`, round B5's),
// in release. W2-4 on lines: every block zoned whole with one land use of each cut through the
// block gesture's lines, written as one step on one worker and on eight, both checks of the
// kernel on every cached cut. F2-5: a line step (a stretch of one street side, then its rezoning
// across cuts, then its undo) on the city bare, and on the city zoned whole, twenty of each: the
// blocks matched and cut and the milliseconds (median, worst), the book's step being what a line
// step holds the core for. F2-2 at the end: a mixed list of a hundred steps on the zoned city (line
// steps across cuts, their undo and redo, streets through blocks as jobs and their removal),
// then the cache against cuts from nothing.
#[test]
#[ignore = "release record on the benchmark city: PARCEL_CITY_ROADS names the file of its roads"]
fn free_parcels_record_on_the_benchmark_city() {
    use crate::simulation::parcels::blocks::bench::{CityRoads, CityStreet};
    use std::sync::Arc;
    let path = std::env::var("PARCEL_CITY_ROADS").expect("PARCEL_CITY_ROADS");
    let city = CityRoads::read(std::path::Path::new(&path)).expect("the city's roads");
    let mut graph = city.graph;
    lay_out(&mut graph);
    let mut roadbed = RoadbedSystem::new(512.0);
    roadbed.compile_dirty(&graph);
    let _ = roadbed.take_rebuilt_owners();
    let base = ParcelBook::from_roads(city.world, &graph, &roadbed);
    let blocks: Vec<RoadBlock> = base.store().road_blocks().blocks;
    eprintln!("F2 record: {} blocks", blocks.len());
    let pool = |threads: usize| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
    };
    // every block's lines of the block gesture
    let whole: Vec<Vec<Point>> = (blocks.iter())
        .flat_map(|b| block_lines(b, base.lines(), &mut MatchCounters::default()))
        .collect();
    let mut zoned_houses = None;
    for (name, land_use) in [
        ("houses", LandUse::ResidentialLow),
        ("apartments", LandUse::ResidentialHigh),
        ("city", LandUse::CommercialMedium),
        ("shops", LandUse::CommercialLow),
        ("industry", LandUse::IndustrialLow),
    ] {
        let mut book = None;
        for threads in [1, 8, 1, 8] {
            let mut b = base.clone_for_test();
            let lines = (whole.iter())
                .map(|p| (LineValue::Land(land_use), p.clone()))
                .collect();
            let started = Instant::now();
            pool(threads).install(|| b.write_lines(lines).expect("valid lines"));
            eprintln!(
                "F2 record: {name}: {} lines, every block matched and cut on {threads} workers {:.1} ms",
                whole.len(),
                ms(started.elapsed())
            );
            book = Some(b);
        }
        let book = book.unwrap();
        let entries = book.contents().free.blocks();
        let parcels: usize = entries.values().map(|e| e.cut.free as usize).sum();
        let [free, parts, multi, outside] = check_cuts(&book);
        eprintln!(
            "F2 record: {name}: {} zoned blocks, {parcels} free parcels; both checks clean on every part: {free} free parcels, {parts} parts, {multi} cuts of more than one part, {outside} cuts with a parcel outside the whole block",
            entries.len()
        );
        if name == "houses" {
            zoned_houses = Some(book);
        }
    }

    // F2-5: a line step on the city bare and zoned whole with houses
    let mut zoned = zoned_houses.unwrap();
    let refs: Vec<&RoadBlock> = blocks.iter().collect();
    let mut stretches: Vec<Vec<Point>> = Vec::new();
    for b in blocks.iter().step_by(blocks.len().max(20) / 20) {
        let Some(at) = inside_point(b) else {
            continue;
        };
        let to = [at[0] + 60_000, at[1]];
        if let Some((_, points)) = stretch_line(&refs, at, to) {
            stretches.push(points);
        }
    }
    for (name, book) in [("bare", &mut base.clone_for_test()), ("zoned", &mut zoned)] {
        let (mut times, mut counts) = (Vec::new(), Vec::new());
        for points in &stretches {
            let before = book.free_counters();
            let started = Instant::now();
            let step = (book.write_lines(vec![(LineValue::Land(LandUse::CommercialLow), points.clone())]))
                .expect("a valid line");
            let rezone = (book.write_lines(vec![(LineValue::Land(LandUse::IndustrialLow), points.clone())]))
                .expect("a valid line");
            book.apply_lines(&rezone, false);
            times.push(ms(started.elapsed()) / 3.0);
            let now = book.free_counters();
            counts.push((now.matching.blocks - before.matching.blocks, now.cuts - before.cuts));
            book.apply_lines(&step, false);
        }
        let (median_ms, worst_ms) = median(&mut times);
        eprintln!(
            "F2 record: a line step on the city {name}, {} stretches: {median_ms:.2} ms median, {worst_ms:.2} ms worst a step; (blocks matched, blocks cut) of three steps each {counts:?}",
            stretches.len()
        );
    }
    let idle = zoned.free_counters();
    zoned.update_in_place(&graph, &roadbed);
    assert_eq!(zoned.free_counters(), idle, "an idle update with the city zoned does nothing");

    // F2-2 on the city: a hundred mixed steps, then the cache from nothing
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
    let (mut jobs, mut undone) = (Vec::new(), Vec::new());
    let uses = LandUse::ALL;
    let mut drawn = false;
    for r in 0..100 {
        let points = &stretches[r % stretches.len()];
        match r % 5 {
            0 | 1 => {
                let value = match r % 7 {
                    5 => LineValue::KeepEmpty,
                    6 => LineValue::Erase,
                    k => LineValue::Land(uses[(r + k) % uses.len()]),
                };
                let step = zoned.write_lines(vec![(value, points.clone())]).unwrap();
                undone.push(step);
            }
            2 => {
                if let Some(step) = undone.pop() {
                    zoned.apply_lines(&step, false);
                    zoned.apply_lines(&step, true);
                    zoned.apply_lines(&step, false);
                }
            }
            _ => {
                let (from, to) = if drawn { (&after, &graph) } else { (&graph, &after) };
                commit_roads(from, to, &mut live);
                let rebuilt = live.take_rebuilt_owners();
                zoned.note_rebuilt(to, &rebuilt, live.generation());
                zoned.spawn(Arc::new(to.clone()), Arc::new(live.clone()));
                if let Some(completion) = zoned.completion() {
                    completion.wait();
                }
                let adoption = zoned.adopt(to, &live);
                jobs.push(adoption.job_ms);
                drawn = !drawn;
            }
        }
    }
    let now = if drawn { &after } else { &graph };
    let fresh = blocks_from_roads(now, &live, zoned.world());
    let contents = zoned.contents();
    contents.check_free(&fresh, zoned.world());
    let (job, job_worst) = median(&mut jobs);
    eprintln!(
        "F2 record: a hundred mixed steps on the zoned city, the cache equals cuts from nothing; {} road jobs, median {job:.2} ms, worst {job_worst:.2} ms; {} lines held",
        jobs.len(),
        zoned.lines().len()
    );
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

// `PERF-46`: an entry's stamp moves when it is made again, and when another entry comes to hold
// one of its keys or no longer does (a key held twice is not offered, section 19.5), and else
// never.
#[test]
fn a_key_held_twice_moves_the_other_entrys_stamp() {
    let mut core = grid_city();
    for (x, z) in [(-100.0, -100.0), (100.0, 100.0)] {
        fill(&mut core, LineValue::Land(LandUse::ResidentialLow), x, z);
    }
    core.adopt_book_and_seal_take();
    let contents = core.parcels.contents();
    let mut free = contents.free.clone();
    let stamps = |free: &free::FreeParcels| {
        free.iter_stamped().map(|(key, _, stamp)| (key, stamp)).collect::<BTreeMap<_, _>>()
    };
    let (key, far) = (block_at(&core, -100.0, -100.0), block_at(&core, 100.0, 100.0));
    let land = free.block(key).unwrap().keys[0];
    let (before, twin) = (stamps(&free), 1u64);
    assert!(free.parcel(land).is_some() && !before.contains_key(&twin));
    free.install_entry(twin, free.block(key).unwrap().clone());
    let held = stamps(&free);
    assert!(free.parcel(land).is_none(), "held twice");
    assert_eq!(held[&key], free.revision());
    assert!(held[&key] > before[&key]);
    assert_eq!(held[&far], before[&far]);
    // the twin is no block of the land: dropped
    let world = *core.parcels.world();
    free.recount(&[(twin, false)], contents.land(), &contents.lines, &contents.built, &world);
    let after = stamps(&free);
    assert!(free.parcel(land).is_some(), "held once again");
    assert!(after[&key] > held[&key]);
    assert_eq!(after[&far], before[&far]);
    assert!(!after.contains_key(&twin));
}
