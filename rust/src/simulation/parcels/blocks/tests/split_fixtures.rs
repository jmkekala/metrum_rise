// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `split` that other test modules use too.

use crate::simulation::network::roadbed::fixtures::{point, road_edge};
use crate::simulation::parcels::{StripsStats, slab_check, split_block};
use crate::simulation::parcels::blocks::{BlockLand, RoadBlocks};
use crate::simulation::parcels::blocks::tests::{Layout, closed_blocks, world_outline};
use crate::simulation::parcels::blocks::tests::holes_fixtures::{
    grid_town, layout_of, lone_road_in_a_block, positive_world, ring_and_road_in_a_block, ring_road,
    square_block, two_roads_in_a_block,
};
use crate::simulation::parcels::blocks::tests::paths_fixtures::{
    border_cap, footpath_cap, roundabout_beside_a_block, tunnel_approach,
};
use crate::simulation::parcels::check::check_parcels;
use crate::simulation::parcels::fixtures::RECORDED_INDUSTRY;
use crate::simulation::parcels::geom::{is_simple, len2, polygons_overlap, sub, twice_area};
use crate::simulation::parcels::strips::strips_with_stats;
use crate::simulation::parcels::types::{Block, EdgeKind, ParcelKind, Point, Profile, SplitMethod};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// The three profiles the box split serves.
pub(crate) const BOX_PROFILES: [(&str, Profile); 3] = [
    ("city", Profile::CITY),
    ("industry", RECORDED_INDUSTRY),
    ("shops", Profile::SHOPS),
];

// The twelve layouts both methods are run on, each with its blocks.
pub(crate) fn split_layouts() -> Vec<(&'static str, RoadBlocks)> {
    let (deep, deep_roads) = square_block(400.0);
    let mut layouts: Vec<(&str, RoadBlocks)> = vec![
        ("four streets", crate::simulation::parcels::blocks::tests::closed_fixtures::four_streets().blocks()),
        (
            "a lone road in a block",
            lone_road_in_a_block(false).blocks(),
        ),
        (
            "a ring road alone",
            ring_road(false).blocks_in(&positive_world()),
        ),
        ("a grid town", grid_town(false).blocks_in(&positive_world())),
        (
            "a block of 400 m",
            layout_of(&deep, &deep_roads, false).blocks(),
        ),
        (
            "a ring road and a road in a block",
            ring_and_road_in_a_block(false).blocks(),
        ),
    ];
    layouts.extend([
        ("two roads in a block", two_roads_in_a_block(false).blocks()),
        (
            "a tunnel's approach",
            tunnel_approach().blocks_in(&positive_world()),
        ),
        ("a cap at a border node", border_cap().blocks()),
        ("a cap with a footpath", footpath_cap().blocks()),
        (
            "a roundabout beside a block",
            roundabout_beside_a_block().blocks(),
        ),
        ("a town with bends", bends_town().blocks()),
    ]);
    layouts
}

/// Ring radii of [`bends_town`] in metres.
const TOWN_RINGS: [f64; 4] = [110.0, 190.0, 270.0, 350.0];

/// Radial streets of [`bends_town`]: one every 30 degrees, the first at 7 degrees.
const TOWN_RADIALS: u32 = 12;

/// The town's centre in metres: off the world's cell lines, so that they cut its land askew.
const TOWN_CENTRE: [f64; 2] = [37.0, -23.0];

// The point at `radius` metres and `degrees` from the town's centre.
pub(super) fn town_point(radius: f64, degrees: f64) -> (f64, f64) {
    let (sin, cos) = degrees.to_radians().sin_cos();
    (TOWN_CENTRE[0] + radius * cos, TOWN_CENTRE[1] + radius * sin)
}

// A two-lane road with sidewalks from node `a` to node `b` through `between` (metres), as a
// drawn curve is stored: one edge with a knot at every point.
fn curve(l: &mut Layout, a: u32, b: u32, between: &[(f64, f64)]) -> usize {
    let mut line = vec![l.graph.node(a).pos];
    line.extend(
        between
            .iter()
            .map(|&(x, z)| point(x as f32, z as f32, false)),
    );
    line.push(l.graph.node(b).pos);
    let mut edge = road_edge(a, b, line, 7.0);
    edge.fwd_lanes = 1;
    edge.bkw_lanes = 1;
    l.graph.add_edge(edge)
}

// The points of an arc of `radius` about the town's centre strictly between `from` and `to`
// degrees, in steps of at most 4 m.
fn arc_between(radius: f64, from: f64, to: f64) -> Vec<(f64, f64)> {
    let length = radius * (to - from).abs().to_radians();
    let steps = (length / 4.0).ceil() as u32;
    (1..steps)
        .map(|i| town_point(radius, from + (to - from) * f64::from(i) / f64::from(steps)))
        .collect()
}

/// A town with bends: four ring streets (radii 110 to 350 m) and twelve radial streets round
/// a centre, 38 closed blocks, in four world cells.
///
/// - Every ring street is an arc drawn in steps of at most 4 m: curbs inside and outside a
///   bend, at four radii.
/// - In the outer band every second radial street has a kink of 33 degrees at a node of its
///   own: a bend with a round join on its outside.
/// - In the middle band every second radial street swings 8 m to one side and back.
/// - Four dead-end roads run from the second ring into the blocks of the inner band, and one
///   from the first ring into the middle: caps in closed blocks.
/// - A curved road stands alone in the middle (a hole), and the land round the town is large
///   land cut by the cell lines.
pub(super) fn bends_town() -> Layout {
    let mut l = Layout::new();
    let node_at = |ring: usize, radial: u32| 1 + ring as u32 * TOWN_RADIALS + radial % TOWN_RADIALS;
    let degrees = |radial: u32| 7.0 + 30.0 * f64::from(radial);
    for (ring, &radius) in TOWN_RINGS.iter().enumerate() {
        for radial in 0..TOWN_RADIALS {
            let (x, z) = town_point(radius, degrees(radial));
            l.node(node_at(ring, radial), x as f32, z as f32);
        }
    }
    let mut next = 1 + TOWN_RINGS.len() as u32 * TOWN_RADIALS;
    let mut add = |l: &mut Layout, at: (f64, f64)| {
        next += 1;
        l.node(next - 1, at.0 as f32, at.1 as f32)
    };
    // the ring streets; the second ring's arcs 1, 4, 7 and 10 are split at their middles, where
    // a dead-end road of 35 m leaves towards the centre
    for (ring, &radius) in TOWN_RINGS.iter().enumerate() {
        for radial in 0..TOWN_RADIALS {
            let (from, to) = (degrees(radial), degrees(radial + 1));
            let (a, b) = (node_at(ring, radial), node_at(ring, radial + 1));
            if ring == 1 && radial % 3 == 1 {
                let middle = (from + to) / 2.0;
                let split = add(&mut l, town_point(radius, middle));
                let end = add(&mut l, town_point(radius - 35.0, middle));
                curve(&mut l, a, split, &arc_between(radius, from, middle));
                curve(&mut l, split, b, &arc_between(radius, middle, to));
                l.road(split, end);
            } else {
                curve(&mut l, a, b, &arc_between(radius, from, to));
            }
        }
    }
    // the radial streets, band by band
    for band in 0..TOWN_RINGS.len() - 1 {
        let (inner, outer) = (TOWN_RINGS[band], TOWN_RINGS[band + 1]);
        for radial in 0..TOWN_RADIALS {
            let (a, b) = (node_at(band, radial), node_at(band + 1, radial));
            let at = degrees(radial);
            match (band, radial % 2) {
                // a swing of 8 m to one side and back, in steps of 4 m
                (1, 1) => {
                    let between: Vec<(f64, f64)> = (1..20)
                        .map(|i| {
                            let t = f64::from(i) / 20.0;
                            let radius = inner + (outer - inner) * t;
                            let swing = 8.0 * (std::f64::consts::PI * t).sin().powi(2);
                            town_point(radius, at + (swing / radius).to_degrees())
                        })
                        .collect();
                    curve(&mut l, a, b, &between);
                }
                // a kink: two straight roads that meet 12 m to one side of the radial line
                (2, 0) => {
                    let middle = (inner + outer) / 2.0;
                    let kink = add(
                        &mut l,
                        town_point(middle, at + (12.0 / middle).to_degrees()),
                    );
                    l.road(a, kink);
                    l.road(kink, b);
                }
                _ => {
                    l.road(a, b);
                }
            }
        }
    }
    // the middle: a dead-end road of 50 m from the first ring, and a curved road alone
    let end = add(&mut l, town_point(TOWN_RINGS[0] - 50.0, degrees(9)));
    l.road(node_at(0, 9), end);
    let (from, to) = (20.0, 160.0);
    let first = add(&mut l, town_point(50.0, from));
    let last = add(&mut l, town_point(50.0, to));
    curve(&mut l, first, last, &arc_between(50.0, from, to));
    l
}

/// The houses' profile: the one the strips serve.
pub(super) const HOUSES: (&str, Profile) = ("houses", Profile::HOUSES);

// A block on which a check found a fault or the split panicked: its key, its smallest vertex in
// the world, its count of vertices, and what the check said.
#[derive(Debug)]
pub(crate) struct Fault {
    key: u64,
    at: Point,
    pub(super) vertices: usize,
    cause: String,
}

// What a split made of a list of blocks with one profile.
#[derive(Debug, Default)]
pub(super) struct SplitCount {
    pub(super) blocks: usize,
    pub(super) parcels: usize,
    pub(super) without_parcel: usize,
    // parcels at the end of a dead-end road (the strips only)
    pub(super) dead_end_parcels: usize,
    // blocks in which the split panicked
    panics: usize,
    // the parcels of each block
    parcels_of: Vec<usize>,
    // faults by cause: a field of the checker's or of the separate check's report
    by_cause: BTreeMap<String, usize>,
    pub(super) faults: Vec<Fault>,
    // time of the split alone, block by block
    times: Vec<Duration>,
    // the strips' own counts, summed over the blocks (zero for the box split)
    pub(super) strips: StripsStats,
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

// The median, the 95th percentile and the greatest of `values`.
pub(super) fn spread<T: Copy + Ord>(values: &[T]) -> [T; 3] {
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
pub(crate) fn record(name: &str, run: impl Fn() -> RoadBlocks + Sync) -> usize {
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
