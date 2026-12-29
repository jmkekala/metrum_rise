// SPDX-License-Identifier: GPL-3.0-or-later

//! The frozen benchmark city's blocks made from nothing (`docs/parcels.md` section 3.15, row
//! B2): a record, run once in release, not part of the default suite.

use crate::nodes::sim::core::PopulatedCity;
use crate::simulation::parcels::blocks::{BlockLand, RoadBlocks, WorldFrame, blocks_with_large_land};
use crate::simulation::parcels::blocks::tests::{closed_blocks, world_outline};
use crate::simulation::parcels::geom::{is_simple, polygons_overlap, twice_area};
use crate::simulation::parcels::types::{Block, EdgeKind, Point};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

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

#[test]
#[ignore = "builds the 30k benchmark city; run once in release under the run lock"]
fn the_benchmark_citys_blocks_from_nothing() {
    // The city the timing rounds use, as they build it. Only its road graph and roadbed are
    // read; the lighter street-grid builder is private to the fixture's module.
    let started = Instant::now();
    let (core, _) = PopulatedCity::build(30_000).into_core();
    let city_s = started.elapsed().as_secs_f64();
    let world = WorldFrame::of_world(&core.config);
    let (graph, roadbed) = (&core.region_graph, &core.transit_network.roadbed);
    let run = || blocks_with_large_land(graph, roadbed, &world);
    let (one, blocks) = timed(1, run);
    let (eight, again) = timed(8, run);
    assert_eq!(blocks, again, "the thread count changes nothing");

    // Every outline passes the split's checks, and no two blocks share area. Bounding boxes
    // sorted by x keep the pairs few.
    let outlines: Vec<Vec<Point>> = blocks.blocks.iter().map(world_outline).collect();
    let mut failing = 0;
    for block in &blocks.blocks {
        let ok = Block::new(&block.input).is_ok()
            && is_simple(&block.input.outline)
            && twice_area(&block.input.outline) > 0;
        failing += usize::from(!ok);
    }
    let bounds: Vec<[i64; 4]> = outlines
        .iter()
        .map(|o| crate::simulation::parcels::blocks::loops::bounds_of(o))
        .collect();
    let mut by_x: Vec<usize> = (0..outlines.len()).collect();
    by_x.sort_by_key(|&i| bounds[i][0]);
    let mut overlapping = 0;
    for (at, &i) in by_x.iter().enumerate() {
        for &j in &by_x[at + 1..] {
            if bounds[j][0] >= bounds[i][2] {
                break;
            }
            if polygons_overlap(&outlines[i], &outlines[j]) {
                overlapping += 1;
            }
        }
    }

    let mut vertices: Vec<usize> = outlines.iter().map(Vec::len).collect();
    vertices.sort_unstable();
    let at = |percent: usize| vertices[(vertices.len() - 1) * percent / 100];
    let closed = closed_blocks(&blocks).len();
    let mut by_cause: BTreeMap<String, usize> = BTreeMap::new();
    for defect in &blocks.defects {
        *by_cause.entry(format!("{:?}", defect.cause)).or_default() += 1;
    }
    let live_edges = graph.edges().iter().filter(|e| !e.deleted).count();
    eprintln!(
        "PARCEL06_CITY {}",
        serde_json::json!({
            "city_build_s": city_s,
            "edges": live_edges,
            "blocks": blocks.blocks.len(),
            "closed": closed,
            "large": blocks.blocks.len() - closed,
            "failing_outlines": failing,
            "overlapping_pairs": overlapping,
            "defects": by_cause,
            "vertices": {"median": at(50), "p95": at(95), "greatest": at(100)},
            "from_nothing_ms": {"one_thread": one.as_secs_f64() * 1e3, "eight": eight.as_secs_f64() * 1e3},
        })
    );
    for defect in &blocks.defects {
        eprintln!(
            "PARCEL06_CITY_DEFECT {:?} at {:?} owners {:?}",
            defect.cause, defect.at, defect.owners
        );
    }
    // round P74-B1: the holes of the overlay's rounding dropped over the ten runs
    eprintln!("P74_HOLES_DROPPED {:?}", crate::simulation::parcels::blocks::large::holes_dropped());
    assert_eq!(failing, 0);
    assert_eq!(overlapping, 0);

    // Round C1, the cell lines (section 3.5, step 3), on the city as built since its cross
    // streets changed (`PARCEL-75`). The city's west edge street runs north and south along
    // x = -3000 with its west curb at x = -3007.5, half a metre east of the cell line
    // x = -3008, through the cells along it. Its land reaches the full 60.5 m across the line,
    // to x = -3068, and no further.
    let held = |p: Point| {
        (blocks.blocks.iter()).find(|b| {
            b.land != BlockLand::Closed
                && crate::simulation::parcels::geom::point_in_polygon(&world_outline(b), p)
                    == crate::simulation::parcels::geom::Place::Inside
        })
    };
    for z in [-2_100, -1_700, -1_300, -800, -300, 200, 700, 1_900] {
        let block = held([-3_065_000, z * 1000]).expect("the west edge street's land");
        assert!(block.input.edge_kind.contains(&EdgeKind::Street));
        let bounds = crate::simulation::parcels::blocks::loops::bounds_of(&world_outline(block));
        assert_eq!((bounds[0], bounds[2]), (-3_068_000, -3_007_500));
        assert!(held([-3_069_000, z * 1000]).is_none());
    }
    // A road runs west from the edge along z = -480, its south curb at z = -475, 27 m north of
    // the cell line z = -448: the land south of it reaches 60.5 m across the line, and the land
    // north of it 60.5 m from its north curb.
    let south = held([-3_300_000, -430_000]).expect("the land south of the road");
    let highest = world_outline(south).iter().map(|p| p[1]).max().unwrap();
    assert_eq!(highest, -414_500);
    let north = held([-3_300_000, -530_000]).expect("the land north of the road");
    let lowest = world_outline(north).iter().map(|p| p[1]).min().unwrap();
    assert_eq!(lowest, -545_500);
}
