// SPDX-License-Identifier: GPL-3.0-or-later

//! The book's free-parcel cache on frontage lines (`PARCEL-06` round W2, `PARCEL-09` round F2,
//! `docs/parcels.md` sections 19.4, 20.2 and 20.8): against cuts from nothing, with the zoned-land
//! raster against one written from nothing, after a mixed list of more than a hundred steps made
//! through the game's own paths (line steps, their undo and redo, road edits, built parcels
//! added and released; bars F2-2 and F2-4); line steps undone and redone exactly, roads that
//! write no line (F2-3); the same cache whatever the adoptions and the workers (W2-6); its cost
//! by counters in towns of three lengths (F2-5); and the release record on the benchmark city.

use super::*;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::roadbed::RoadbedSystem;
use crate::simulation::network::roadbed::fixtures::{finalize, point, road_edge};
use crate::simulation::network::types::NodeType;
use crate::simulation::parcels::blocks::bench::{commit_roads, lay_out, split};
use crate::simulation::parcels::blocks::{RoadBlock, blocks_from_roads};
use crate::simulation::parcels::frontage::{LineValue, MatchCounters};
use std::time::{Duration, Instant};
use super::fixtures::{check_cuts, inside_point, median};

// ---------------------------------------------------------------------------------------------
// The game's own paths.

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

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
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
