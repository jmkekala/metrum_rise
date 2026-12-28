// SPDX-License-Identifier: GPL-3.0-or-later

//! Both split methods on the blocks the roads give (`docs/parcels.md` section 3.15, rows B3
//! and B4): every block of the hand-made layouts and of a town with bends cut with the three
//! box profiles and with the houses' strips and put through both checks, and the records of the
//! benchmark city and the town.
//!
//! On these blocks nothing is guessed: the dead-end sides and the edge kinds are the road
//! graph's (section 3.9), and the strips read them as the block gives them.

use super::super::super::check::check_parcels;
use super::super::super::geom::{len2, sub};
use super::super::super::slab_check;
use super::super::super::strips::strips_with_stats;
use super::super::super::types::{ParcelKind, Profile, SplitMethod};
use super::super::super::{StripsStats, split_block};
use super::*;
use crate::nodes::sim::core::PopulatedCity;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};
use super::split_fixtures::{BOX_PROFILES, bends_town, split_layouts};

/// The houses' profile: the one the strips serve.
const HOUSES: (&str, Profile) = ("houses", Profile::HOUSES);

// A block on which a check found a fault or the split panicked: its key, its smallest vertex in
// the world, its count of vertices, and what the check said.
#[derive(Debug)]
struct Fault {
    key: u64,
    at: Point,
    vertices: usize,
    cause: String,
}

// What a split made of a list of blocks with one profile.
#[derive(Debug, Default)]
pub(super) struct SplitCount {
    blocks: usize,
    parcels: usize,
    without_parcel: usize,
    // parcels at the end of a dead-end road (the strips only)
    dead_end_parcels: usize,
    // blocks in which the split panicked
    panics: usize,
    // the parcels of each block
    parcels_of: Vec<usize>,
    // faults by cause: a field of the checker's or of the separate check's report
    by_cause: BTreeMap<String, usize>,
    faults: Vec<Fault>,
    // time of the split alone, block by block
    times: Vec<Duration>,
    // the strips' own counts, summed over the blocks (zero for the box split)
    strips: StripsStats,
}

// Adds one block's strips counts to the sum.
fn add_stats(sum: &mut StripsStats, s: &StripsStats) {
    sum.skeleton_failed += s.skeleton_failed;
    sum.grown_twice += s.grown_twice;
    sum.no_rear += s.no_rear;
    sum.joins += s.joins;
    sum.flat_rears += s.flat_rears;
    sum.last_resorts += s.last_resorts;
    sum.unbuilt += s.unbuilt;
    sum.not_polygon += s.not_polygon;
    sum.dropped += s.dropped;
    sum.recut += s.recut;
    sum.lost += s.lost;
    sum.regions += s.regions;
}

// Cuts every block with `profile` through `split_block` and puts each result through the
// kernel's checker and the separate check. A split that panics is a fault of its block, and
// the other blocks are still cut.
pub(super) fn split_all(blocks: &RoadBlocks, profile: &Profile) -> SplitCount {
    let mut count = SplitCount::default();
    for road_block in &blocks.blocks {
        let block = Block::new(&road_block.input).expect("the split accepts the block");
        let started = Instant::now();
        let cut = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            split_block(&block, profile)
        }));
        count.times.push(started.elapsed());
        count.blocks += 1;
        let parcels = match cut {
            Ok(parcels) => parcels,
            Err(panic) => {
                let said = panic
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()))
                    .unwrap_or_default();
                count.panics += 1;
                count.parcels_of.push(0);
                *count.by_cause.entry("panic".to_string()).or_default() += 1;
                count.faults.push(Fault {
                    key: road_block.input.key,
                    at: world_outline(road_block)[0],
                    vertices: road_block.input.outline.len(),
                    cause: format!("panic: {said}"),
                });
                continue;
            }
        };
        if profile.method == SplitMethod::Strips {
            // the counts of the same cut, taken apart from the timed one
            add_stats(&mut count.strips, &strips_with_stats(&block, profile).1);
        }
        count.parcels += parcels.len();
        count.parcels_of.push(parcels.len());
        count.without_parcel += usize::from(parcels.is_empty());
        count.dead_end_parcels += (parcels.iter())
            .filter(|p| p.kind == ParcelKind::DeadEnd)
            .count();
        let v = check_parcels(&block, profile, &parcels);
        let s = slab_check::check_block(block.outline(), parcels.iter().map(|p| &p.polygon[..]));
        let mut causes: Vec<(&str, u32)> = vec![
            ("checker: overlap", v.overlap),
            ("checker: built overlap", v.built_overlap),
            ("checker: outside the land", v.outside),
            ("checker: bad polygon", v.bad_polygon),
            ("checker: frontage", v.frontage),
            ("checker: rectangle", v.rectangle),
            ("separate check: overlap", s.overlapping_pairs),
            ("separate check: outside the land", s.outside),
            ("separate check: invalid polygon", s.invalid),
        ];
        causes.retain(|&(_, found)| found > 0);
        if causes.is_empty() {
            continue;
        }
        for &(cause, found) in &causes {
            *count.by_cause.entry(cause.to_string()).or_default() += found as usize;
        }
        count.faults.push(Fault {
            key: road_block.input.key,
            at: world_outline(road_block)[0],
            vertices: road_block.input.outline.len(),
            cause: format!("{causes:?}"),
        });
    }
    count
}

// Per profile (city, industry, shops): parcels, and blocks without a parcel.
type Parcels = [(usize, usize); 3];
// A layout's name, its count of blocks, and what the three profiles made of them.
type Counted = (&'static str, usize, Parcels);

// Every block of `blocks` with the three profiles: no fault in either check. Returns the
// counts of blocks, and per profile of parcels and of blocks without a parcel.
fn assert_clean(name: &str, blocks: &RoadBlocks) -> (usize, Parcels) {
    assert_eq!(causes(blocks), [], "{name}");
    let mut counts = [(0, 0); 3];
    for (index, (profile_name, profile)) in BOX_PROFILES.iter().enumerate() {
        let count = split_all(blocks, profile);
        assert!(
            count.faults.is_empty(),
            "{name}, {profile_name}: {:?}",
            count.faults
        );
        counts[index] = (count.parcels, count.without_parcel);
    }
    (blocks.blocks.len(), counts)
}

#[test]
fn the_box_split_is_clean_on_every_block_of_the_layouts() {
    let layouts = split_layouts();
    let got: Vec<Counted> = layouts
        .iter()
        .map(|(name, blocks)| {
            let (count, parcels) = assert_clean(name, blocks);
            (*name, count, parcels)
        })
        .collect();
    let want: [Counted; 12] = [
        ("four streets", 9, [(26, 0), (20, 0), (18, 0)]),
        ("a lone road in a block", 10, [(27, 0), (21, 0), (19, 0)]),
        ("a ring road alone", 3, [(26, 0), (28, 0), (24, 0)]),
        ("a grid town", 6, [(32, 0), (32, 0), (27, 0)]),
        ("a block of 400 m", 9, [(78, 0), (90, 0), (73, 0)]),
        (
            "a ring road and a road in a block",
            12,
            [(115, 0), (121, 0), (101, 0)],
        ),
        ("two roads in a block", 11, [(27, 0), (20, 0), (18, 0)]),
        ("a tunnel's approach", 2, [(4, 0), (4, 0), (4, 0)]),
        ("a cap at a border node", 9, [(26, 0), (20, 0), (17, 0)]),
        ("a cap with a footpath", 9, [(26, 0), (20, 0), (18, 0)]),
        (
            "a roundabout beside a block",
            5,
            [(26, 0), (24, 0), (23, 0)],
        ),
        ("a town with bends", 42, [(261, 0), (219, 0), (174, 0)]),
    ];
    assert_eq!(got, want);
}

// A layout's name and what the strips made of it: blocks, parcels, blocks without a parcel,
// and parcels at a dead end.
type Housed = (&'static str, [usize; 4]);

// The strips on game blocks for the first time (round B4): every block of the twelve layouts
// cut with the houses' profile through `split_block`, no panic and no fault in either check.
// The dead ends are the road graph's caps; nothing is guessed from an outline's shape.
#[test]
fn the_strips_are_clean_on_every_block_of_the_layouts() {
    let got: Vec<Housed> = split_layouts()
        .iter()
        .map(|(name, blocks)| {
            assert_eq!(causes(blocks), [], "{name}");
            let count = split_all(blocks, &HOUSES.1);
            assert!(count.faults.is_empty(), "{name}: {:?}", count.faults);
            let counted = [
                count.blocks,
                count.parcels,
                count.without_parcel,
                count.dead_end_parcels,
            ];
            (*name, counted)
        })
        .collect();
    // round P80-L4 (`PARCEL-80`): the strips are parted at live outer street corners, the
    // corner's two pieces sharing the fan: the ring road alone 51 to 49 parcels, the grid town
    // 62 to 63, the ring road and a road 202 to 197, the roundabout beside a block 45 to 44
    let want: [Housed; 12] = [
        ("four streets", [9, 34, 0, 0]),
        ("a lone road in a block", [10, 30, 0, 0]),
        ("a ring road alone", [3, 49, 0, 0]),
        ("a grid town", [6, 63, 0, 0]),
        ("a block of 400 m", [9, 133, 0, 0]),
        ("a ring road and a road in a block", [12, 197, 0, 4]),
        ("two roads in a block", [11, 28, 1, 0]),
        ("a tunnel's approach", [2, 13, 0, 0]),
        ("a cap at a border node", [9, 34, 0, 0]),
        ("a cap with a footpath", [9, 34, 0, 0]),
        ("a roundabout beside a block", [5, 44, 0, 0]),
        ("a town with bends", [42, 422, 0, 6]),
    ];
    assert_eq!(got, want);
}

#[test]
fn the_town_with_bends_has_its_blocks_caps_and_round_joins() {
    let blocks = bends_town().blocks();
    assert_eq!(causes(&blocks), []);
    let closed = closed_blocks(&blocks);
    // 36 blocks between the rings and the radial streets, the middle in two pieces (the hole
    // cut through the road that stands alone there), and the land round the town in the four
    // world cells it lies in
    assert_eq!((blocks.blocks.len(), closed.len()), (42, 38));
    for cell in [(3, 3), (3, 4), (4, 3), (4, 4)] {
        let land = BlockLand::Large { cell };
        assert_eq!(blocks.blocks.iter().filter(|b| b.land == land).count(), 1);
    }
    // five dead-end roads and the two ends of the road that stands alone: seven caps
    let dead_ends: usize = closed
        .iter()
        .map(|b| b.input.sides.iter().filter(|s| s.dead_end).count())
        .sum();
    assert_eq!(dead_ends, 7);
    // A block of the outer band beside a kinked street: the ring's arcs inside and outside
    // the bend, and the kink's round join, of which every sample is kept.
    let kinked = closed
        .iter()
        .find(|b| world_outline(b)[0] == [-304_137, -74_445])
        .expect("the block");
    assert_eq!(kinds(kinked), "s15 c4 s1 c4 s33 c5 s8 c5");
    assert_eq!(kinked.input.sides.len(), 4);
    // vertices per block: the median, the 95th percentile, the greatest; and their sum
    let vertices: Vec<usize> = blocks
        .blocks
        .iter()
        .map(|b| b.input.outline.len())
        .collect();
    assert_eq!(spread(&vertices), [75, 162, 183]);
    // one fewer than before round B4b: the part of large land in cell (4, 4) lost a vertex
    // 15 cm beside the cell line `y = 0`, where its curb is now thinned from the line; four
    // more since round C1, where the parts of large land reach across the cell lines
    assert_eq!(vertices.iter().sum::<usize>(), 3425);
}

// The median, the 95th percentile and the greatest of `values`.
fn spread<T: Copy + Ord>(values: &[T]) -> [T; 3] {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    let at = |percent: usize| sorted[(sorted.len() - 1) * percent / 100];
    [at(50), at(95), at(100)]
}

// The best of five runs on a pool of `threads` workers, with the blocks of the last run.
fn timed(threads: usize, run: impl Fn() -> RoadBlocks + Sync) -> (Duration, RoadBlocks) {
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .expect("a worker pool");
    let mut best = Duration::MAX;
    let mut blocks = RoadBlocks::default();
    for _ in 0..5 {
        let started = Instant::now();
        blocks = pool.install(&run);
        best = best.min(started.elapsed());
    }
    (best, blocks)
}

// One record: the blocks of a graph from nothing on one worker and on eight, their vertices,
// and the split of every block with the three box profiles and the houses' strips, checked and
// timed. Prints one
// `PARCEL06_SPLIT` line, one `PARCEL06_SPLIT_FAULT` line per block with a fault, one
// `PARCEL06_SPLIT_EMPTY` line per block that gave no parcel and one `PARCEL06_SPLIT_DEFECT`
// line per defect; returns the count of faults.
fn record(name: &str, run: impl Fn() -> RoadBlocks + Sync) -> usize {
    let (one, blocks) = timed(1, &run);
    let (eight, again) = timed(8, &run);
    assert_eq!(blocks, again, "the thread count changes nothing");
    check_all(&blocks);
    let vertices: Vec<usize> = blocks
        .blocks
        .iter()
        .map(|b| b.input.outline.len())
        .collect();
    let closed = closed_blocks(&blocks).len();
    let mut defects: BTreeMap<String, usize> = BTreeMap::new();
    for defect in &blocks.defects {
        *defects.entry(format!("{:?}", defect.cause)).or_default() += 1;
        eprintln!(
            "PARCEL06_SPLIT_DEFECT {name} {:?} at {:?} owners {:?}",
            defect.cause, defect.at, defect.owners
        );
    }
    let mut faults = 0;
    let mut profiles = serde_json::Map::new();
    for (profile_name, profile) in BOX_PROFILES.iter().chain([&HOUSES]) {
        // the best of three passes for the times; the counts of the last
        let mut count = split_all(&blocks, profile);
        for _ in 0..2 {
            let again = split_all(&blocks, profile);
            for (best, time) in count.times.iter_mut().zip(&again.times) {
                *best = (*best).min(*time);
            }
        }
        let total: Duration = count.times.iter().sum();
        let micros: Vec<u64> = count.times.iter().map(|t| t.as_micros() as u64).collect();
        for fault in &count.faults {
            eprintln!(
                "PARCEL06_SPLIT_FAULT {name} {profile_name} key {:016x} at {:?}, {} vertices: {}",
                fault.key, fault.at, fault.vertices, fault.cause
            );
        }
        faults += count.faults.len();
        // which land gave no parcel, and the block that took the longest
        let empty = |closed: bool| {
            (blocks.blocks.iter().zip(&count.parcels_of))
                .filter(|(b, parcels)| **parcels == 0 && (b.land == BlockLand::Closed) == closed)
                .count()
        };
        let slowest = (0..count.blocks)
            .max_by_key(|&i| count.times[i])
            .unwrap_or(0);
        for (block, _) in (blocks.blocks.iter().zip(&count.parcels_of)).filter(|(_, p)| **p == 0) {
            let outline = &block.input.outline;
            let b = super::super::loops::bounds_of(outline);
            let n = outline.len();
            // the summed length of its street edges, in metres
            let street: f64 = (0..n)
                .filter(|&e| block.input.edge_kind[e] == EdgeKind::Street)
                .map(|e| (len2(sub(outline[(e + 1) % n], outline[e])) as f64).sqrt() / 1e3)
                .sum();
            eprintln!(
                "PARCEL06_SPLIT_EMPTY {name} {profile_name} {:?} at {:?}: {n} vertices, \
                 {:.1} m2, box {:.1} m by {:.1} m, street edges {street:.1} m",
                block.land,
                world_outline(block)[0],
                twice_area(outline) as f64 / 2e6,
                (b[2] - b[0]) as f64 / 1e3,
                (b[3] - b[1]) as f64 / 1e3,
            );
        }
        profiles.insert(
            profile_name.to_string(),
            serde_json::json!({
                "parcels": count.parcels,
                "blocks_without_a_parcel": {
                    "all": count.without_parcel,
                    "closed": empty(true),
                    "large": empty(false),
                },
                "slowest_block": {
                    "us": micros.get(slowest),
                    "vertices": vertices.get(slowest),
                    "parcels": count.parcels_of.get(slowest),
                },
                "dead_end_parcels": count.dead_end_parcels,
                "blocks_with_a_dead_end_side": blocks.blocks.iter()
                    .filter(|b| b.input.sides.iter().any(|s| s.dead_end)).count(),
                "strips": format!("{:?}", count.strips),
                "panics": count.panics,
                "blocks_with_a_fault": count.faults.len(),
                "faults_by_cause": count.by_cause,
                "split_ms": total.as_secs_f64() * 1e3,
                "us_per_block": {
                    "mean": total.as_secs_f64() * 1e6 / count.blocks.max(1) as f64,
                    "median_p95_greatest": spread(&micros),
                },
                "us_per_parcel": total.as_secs_f64() * 1e6 / count.parcels.max(1) as f64,
                "us_per_vertex": total.as_secs_f64() * 1e6
                    / vertices.iter().sum::<usize>().max(1) as f64,
            }),
        );
    }
    eprintln!(
        "PARCEL06_SPLIT {}",
        serde_json::json!({
            "name": name,
            "blocks": blocks.blocks.len(),
            "closed": closed,
            "large": blocks.blocks.len() - closed,
            "defects": defects,
            "vertices_median_p95_greatest": spread(&vertices),
            "vertices_total": vertices.iter().sum::<usize>(),
            "from_nothing_ms": {
                "one_thread": one.as_secs_f64() * 1e3,
                "eight": eight.as_secs_f64() * 1e3,
            },
            "profiles": profiles,
        })
    );
    faults
}

// What every result must satisfy, as [`check`] has it, with the pairs of blocks found by
// their boxes: a city has too many blocks to compare each with every other.
fn check_all(blocks: &RoadBlocks) {
    let outlines: Vec<Vec<Point>> = blocks.blocks.iter().map(world_outline).collect();
    for block in &blocks.blocks {
        let normal = Block::new(&block.input).expect("the split accepts the block");
        assert_eq!(normal.outline(), &block.input.outline[..]);
        assert!(is_simple(&block.input.outline) && twice_area(&block.input.outline) > 0);
    }
    let bounds: Vec<[i64; 4]> = outlines
        .iter()
        .map(|o| super::super::loops::bounds_of(o))
        .collect();
    let mut by_x: Vec<usize> = (0..outlines.len()).collect();
    by_x.sort_by_key(|&i| bounds[i][0]);
    for (at, &i) in by_x.iter().enumerate() {
        for &j in &by_x[at + 1..] {
            if bounds[j][0] >= bounds[i][2] {
                break;
            }
            assert!(
                !polygons_overlap(&outlines[i], &outlines[j]),
                "blocks are disjoint"
            );
        }
    }
}

#[test]
#[ignore = "a timed record; run once in release, pinned, under the timing lock"]
fn the_town_with_bends_split_and_timed() {
    let mut l = bends_town();
    finalize(&mut l.graph);
    let roadbed = compiled(&l.graph);
    let world = world();
    let faults = record("town_with_bends", || {
        blocks_with_large_land(&l.graph, &roadbed, &world)
    });
    assert_eq!(faults, 0);
    let blocks = blocks_with_large_land(&l.graph, &roadbed, &world);
    assert_eq!(crate::simulation::parcels::blocks::tests::reach_fixtures::record_reach("town_with_bends", &blocks), 0);
}

#[test]
#[ignore = "builds the 30k benchmark city; run once in release under the run lock"]
fn the_benchmark_citys_blocks_split_and_timed() {
    let (core, _) = PopulatedCity::build(30_000).into_core();
    let world = WorldFrame::of_world(&core.config);
    let (graph, roadbed) = (&core.region_graph, &core.transit_network.roadbed);
    let faults = record("benchmark_city", || {
        blocks_with_large_land(graph, roadbed, &world)
    });
    assert_eq!(faults, 0);
    let blocks = blocks_with_large_land(graph, roadbed, &world);
    assert_eq!(crate::simulation::parcels::blocks::tests::reach_fixtures::record_reach("benchmark_city", &blocks), 0);
}

// Round B5: a road network drawn on real ground. The repository's Kuopio reference save
// (`benchmarks/fixtures/kuopio-terrain`: 70 curved roads of 8.3 km on hills between 89 and
// 207 m, no bridge, no roundabout, no building) is loaded as the terrain tests load it; its
// blocks are made from nothing and every block is cut with the four profiles and put through
// both checks. A record: the faults are counted and printed, not asserted.
#[test]
#[ignore = "loads the Kuopio reference save; a record, run once in release"]
fn the_kuopio_reference_saves_blocks_split_and_timed() {
    let mut core = crate::nodes::sim::core::street_scene::scene_core();
    core.load_game_internal(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../benchmarks/fixtures/kuopio-terrain/kuopio-terrain-map.sqlite"
    ))
    .expect("the reference save loads");
    let world = WorldFrame::of_world(&core.config);
    let (graph, roadbed) = (&core.region_graph, &core.transit_network.roadbed);
    let roads = graph.edges().iter().filter(|e| !e.deleted).count();
    eprintln!("PARCEL06_KUOPIO roads {roads}, world {world:?}");
    let faults = record("kuopio_reference_save", || {
        blocks_with_large_land(graph, roadbed, &world)
    });
    eprintln!("PARCEL06_KUOPIO blocks with a fault, all profiles: {faults}");
    let blocks = blocks_with_large_land(graph, roadbed, &world);
    let faults = crate::simulation::parcels::blocks::tests::reach_fixtures::record_reach("kuopio_reference_save", &blocks);
    eprintln!("PARCEL06_KUOPIO blocks with a fault under the reach rule: {faults}");
}
