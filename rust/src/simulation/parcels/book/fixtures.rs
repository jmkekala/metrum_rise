// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `book::tests` that other test modules use too.

use crate::nodes::sim::core::{RoadCommitRequest, SimCore};
use crate::simulation::core::config::WorldConfig;
use crate::simulation::economy::city_books::CityTreasury;
use crate::simulation::network::graph::RoadParking;
use crate::simulation::network::road_edit::RoadProfile;
use crate::simulation::network::road_types::RoadAttributes;
use crate::simulation::parcels::slab_check;
use crate::simulation::parcels::blocks::{RoadBlock, blocks_from_roads};
use crate::simulation::parcels::book::ParcelBook;
use crate::simulation::parcels::check::check_parcels;
use crate::simulation::parcels::frontage::LineValue;
use crate::simulation::parcels::types::{Block, Point};
use godot::prelude::Vector3;
use std::time::Instant;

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

// The median and worst of `v`.
pub(super) fn median(v: &mut [f64]) -> (f64, f64) {
    v.sort_by(f64::total_cmp);
    (v[v.len() / 2], v[v.len() - 1])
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
