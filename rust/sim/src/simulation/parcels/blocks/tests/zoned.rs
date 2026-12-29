// SPDX-License-Identifier: GPL-3.0-or-later

//! The maker of zoned blocks on open land (`docs/parcels.md` section 20.32, round U1): hand-made
//! layouts zoned by frontage lines, against the rules and against today's block maker.

use super::super::super::frontage::{FrontageLines, LineValue};
use super::super::super::geom::{Place, len2, point_in_polygon, polygons_overlap, sub, twice_area};
use super::super::super::hash::mix;
use super::super::super::land_use::LandUse;
use super::super::overlay::intersection;
use super::super::{BlockStore, ZONED_BLOCK_BOUND_MM, ZonedBlocks};
use super::*;

// A world of 4,096 m from the origin: cell lines at multiples of 512 m.
fn positive_world() -> WorldFrame {
    WorldFrame::new((0.0, 0.0), (4096.0, 4096.0))
}

// Metres to the lattice.
fn mm(points: &[(f64, f64)]) -> Vec<Point> {
    (points.iter())
        .map(|&(x, y)| [(x * 1000.0).round() as i64, (y * 1000.0).round() as i64])
        .collect()
}

// The layout's store, made from nothing, and today's blocks from nothing.
fn store_of(l: &mut Layout, world: WorldFrame) -> (BlockStore, RoadBlocks) {
    finalize(&mut l.graph);
    let mut roadbed = compiled(&l.graph);
    let mut store = BlockStore::new(world);
    let rebuilt = roadbed.take_rebuilt_owners();
    store.note_rebuilt(&l.graph, &rebuilt);
    store.update(&l.graph, &roadbed);
    // the store holds the closed blocks; large land as the store made it before round U4
    let today = blocks_with_large_land(&l.graph, &roadbed, &world);
    let closed: Vec<&RoadBlock> =
        (today.blocks.iter()).filter(|b| b.land == BlockLand::Closed).collect();
    let held = store.road_blocks();
    assert!(held.blocks.iter().eq(closed), "the store holds today's closed blocks");
    (store, today)
}

// Lines of houses along the given curbs (metres, the land on the left), drawn in order.
fn houses(world: WorldFrame, strokes: &[&[(f64, f64)]]) -> FrontageLines {
    let mut lines = FrontageLines::new(world);
    for stroke in strokes {
        (lines.draw(LineValue::Land(LandUse::ResidentialLow), mm(stroke), None))
            .expect("a valid line");
    }
    lines
}

// The zoned blocks, checked as the block maker's output is (each passes the split's check, in
// normal form, disjoint) and against today's land: each lies in today's blocks of large land,
// up to the seams, so it holds no road land and no closed block.
fn zoned(store: &BlockStore, today: &RoadBlocks, lines: &FrontageLines) -> ZonedBlocks {
    let made = store.zoned_blocks(lines, &[]);
    assert_eq!(made.defects, [], "no defect");
    check(&RoadBlocks {
        blocks: made.blocks.clone(),
        defects: Vec::new(),
    });
    let large: Vec<Vec<Point>> = (today.blocks.iter())
        .filter(|b| matches!(b.land, BlockLand::Large { .. }))
        .map(world_outline)
        .collect();
    let closed: Vec<Vec<Point>> = (today.blocks.iter())
        .filter(|b| b.land == BlockLand::Closed)
        .map(world_outline)
        .collect();
    for block in &made.blocks {
        let outline = world_outline(block);
        let held = intersection([0, 0], std::slice::from_ref(&outline), &large).expect("in range");
        let held: i128 = (held.iter())
            .map(|s| twice_area(&s.outer) + s.holes.iter().map(|h| twice_area(h)).sum::<i128>())
            .sum();
        let perimeter: i128 = (0..outline.len())
            .map(|i| {
                let d = sub(outline[(i + 1) % outline.len()], outline[i]);
                (len2(d) as f64).sqrt() as i128
            })
            .sum();
        // a seam of at most 3 mm along the outline is in no block of today's
        assert!(
            twice_area(&outline) - held <= 2 * 3 * perimeter,
            "a zoned block lies in today's large land: {} of {} mm2 out",
            (twice_area(&outline) - held) / 2,
            twice_area(&outline) / 2
        );
        for c in &closed {
            assert!(!polygons_overlap(&outline, c), "no closed block's land");
        }
    }
    made
}

fn point_key(p: Point) -> u64 {
    mix(mix(p[0] as u64) ^ p[1] as u64)
}

fn lone_road(from: (f32, f32), to: (f32, f32)) -> Layout {
    let mut l = Layout::new();
    l.node(0, from.0, from.1);
    l.node(1, to.0, to.1);
    l.road(0, 1);
    l
}

#[test]
fn a_straight_street_across_a_cell_line_is_one_block_with_nothing_on_the_line() {
    // section 3.5's example 2, zoned on its north side: today two blocks meet on `x = 512`
    let world = positive_world();
    let (store, today) = store_of(&mut lone_road((300.0, 200.0), (800.0, 200.0)), world);
    let north_today = (today.blocks.iter())
        .filter(|b| world_outline(b)[0][1] >= 205_000)
        .count();
    assert_eq!(north_today, 2);

    let lines = houses(world, &[&[(300.0, 205.0), (800.0, 205.0)]]);
    let made = zoned(&store, &today, &lines);
    assert_eq!(made.blocks.len(), 1);
    let block = &made.blocks[0];
    assert_eq!(
        world_outline(block),
        mm(&[
            (300.0, 205.0),
            (800.0, 205.0),
            (800.0, 265.5),
            (300.0, 265.5)
        ])
    );
    assert_eq!(kinds(block), "s1 -3");
    // one side from node to node: no key on the line
    let sides: Vec<(u64, u64)> = (block.input.sides.iter())
        .map(|s| (s.start_key, s.end_key))
        .collect();
    assert_eq!(sides, [(key(0, Role::Start, 0), key(1, Role::End, 0))]);
    assert_eq!(block.land, BlockLand::Large { cell: (0, 0) });
    assert!(made.parted.is_empty());

    // part of the side: square ends keyed by their points
    let lines = houses(world, &[&[(350.0, 205.0), (700.0, 205.0)]]);
    let made = zoned(&store, &today, &lines);
    assert_eq!(made.blocks.len(), 1);
    let block = &made.blocks[0];
    assert_eq!(
        world_outline(block),
        mm(&[
            (350.0, 205.0),
            (700.0, 205.0),
            (700.0, 265.5),
            (350.0, 265.5)
        ])
    );
    let side = block.input.sides[0];
    assert_eq!(
        (side.start_key, side.end_key),
        (point_key([350_000, 205_000]), point_key([700_000, 205_000]))
    );
}

#[test]
fn a_stretch_that_ends_at_a_corner_reaches_the_next_streets_curb() {
    // an L: a street east from the corner (100, 100) and one north from it
    let world = positive_world();
    let mut l = Layout::new();
    l.node(0, 100.0, 100.0);
    l.node(1, 400.0, 100.0);
    l.node(2, 100.0, 400.0);
    l.road(0, 1);
    l.road(0, 2);
    let (store, today) = store_of(&mut l, world);

    // the inside of the corner, zoned along the east street only, up to the corner
    let lines = houses(world, &[&[(100.0, 105.0), (400.0, 105.0)]]);
    let made = zoned(&store, &today, &lines);
    let outlines: Vec<Vec<Point>> = made.blocks.iter().map(world_outline).collect();
    assert_eq!(made.blocks.len(), 1, "{outlines:?}");
    let outline = world_outline(&made.blocks[0]);
    let least_x = outline.iter().map(|p| p[0]).min().unwrap();
    // the north street's east curb is `x = 105`: the land reaches it
    assert!(
        (least_x - 105_000).abs() <= 2,
        "reaches the next curb: {least_x}"
    );
    // its edge along that curb is a street edge, unzoned (rule 6): a second side
    assert_eq!(made.blocks[0].input.sides.len(), 2);

    // both streets of the corner: one block round it, a side on each street
    let lines = houses(
        world,
        &[
            &[(100.0, 105.0), (400.0, 105.0)],
            &[(105.0, 400.0), (105.0, 100.0)],
        ],
    );
    let made = zoned(&store, &today, &lines);
    assert_eq!(made.blocks.len(), 1);
    let block = &made.blocks[0];
    assert_eq!(block.input.sides.len(), 2);
    let outline = world_outline(block);
    assert!(outline.contains(&[400_000, 105_000]) && outline.contains(&[105_000, 400_000]));
}

#[test]
fn a_slanted_corner_leaves_no_seam_between_the_strip_and_the_run() {
    // the user's corner of 2026-12-11 in small: neither street on an axis, the east street
    // zoned from the corner, the north street from 40 m past it; the strip produced through the
    // corner and the east run's apron share a line the clip rounds, and the run up the north
    // street closes the land round the seam between them
    let world = positive_world();
    let mut l = Layout::new();
    l.node(0, 100.0, 100.0);
    l.node(1, 400.0, 112.59);
    l.node(2, 100.15, 400.0);
    l.road(0, 1);
    l.road(0, 2);
    let (store, today) = store_of(&mut l, world);
    let lines = houses(
        world,
        &[
            &[(100.0, 105.0), (400.0, 117.59)],
            &[(105.15, 400.0), (105.02, 140.0)],
        ],
    );
    let made = zoned(&store, &today, &lines);
    let outlines: Vec<Vec<Point>> = made.blocks.iter().map(world_outline).collect();
    assert_eq!(
        made.blocks.len(),
        1,
        "one block, not parted round a seam: {outlines:?}"
    );
}

#[test]
fn two_stretches_back_to_back_in_shallow_land_are_one_block() {
    // two streets 80 m apart: 70 m between the curbs, less than two reaches
    let world = positive_world();
    let mut l = Layout::new();
    l.node(0, 100.0, 100.0);
    l.node(1, 400.0, 100.0);
    l.node(2, 100.0, 180.0);
    l.node(3, 400.0, 180.0);
    l.road(0, 1);
    l.road(2, 3);
    let (store, today) = store_of(&mut l, world);
    let lines = houses(
        world,
        &[
            &[(150.0, 105.0), (350.0, 105.0)],
            &[(350.0, 175.0), (150.0, 175.0)],
        ],
    );
    let made = zoned(&store, &today, &lines);
    assert_eq!(made.blocks.len(), 1);
    let block = &made.blocks[0];
    assert_eq!(block.input.sides.len(), 2);
    assert_eq!(
        world_outline(block),
        mm(&[
            (150.0, 105.0),
            (350.0, 105.0),
            (350.0, 175.0),
            (150.0, 175.0)
        ])
    );
}

#[test]
fn land_across_another_road_is_dropped() {
    // a street along `y = 100` and a road 40 m north of it: the street's reach crosses it
    let world = positive_world();
    let mut l = Layout::new();
    l.node(0, 100.0, 100.0);
    l.node(1, 400.0, 100.0);
    l.node(2, 100.0, 140.0);
    l.node(3, 400.0, 140.0);
    l.road(0, 1);
    l.road(2, 3);
    let (store, today) = store_of(&mut l, world);
    let lines = houses(world, &[&[(150.0, 105.0), (350.0, 105.0)]]);
    let made = zoned(&store, &today, &lines);
    assert_eq!(made.blocks.len(), 1);
    assert_eq!(made.counters.dropped, 1, "the land beyond the road");
    assert_eq!(
        world_outline(&made.blocks[0]),
        mm(&[
            (150.0, 105.0),
            (350.0, 105.0),
            (350.0, 135.0),
            (150.0, 135.0)
        ])
    );
}

// A small town: a closed block, streets running out of it into open land across cell lines,
// zoned in pieces.
fn town() -> (Layout, Vec<Vec<(f64, f64)>>) {
    let mut l = Layout::new();
    let nodes = [
        (400.0, 400.0),
        (600.0, 400.0),
        (600.0, 600.0),
        (400.0, 600.0),
        (900.0, 400.0),
        (600.0, 1000.0),
        (150.0, 400.0),
    ];
    for (id, &(x, z)) in nodes.iter().enumerate() {
        l.node(id as u32, x, z);
    }
    for (a, b) in [(0, 1), (1, 2), (2, 3), (3, 0), (1, 4), (2, 5), (0, 6)] {
        l.road(a, b);
    }
    let strokes = vec![
        // south of the east street, both sides of the north street, north of the west street
        vec![(880.0, 395.0), (620.0, 395.0)],
        vec![(605.0, 980.0), (605.0, 620.0)],
        vec![(595.0, 620.0), (595.0, 980.0)],
        vec![(170.0, 405.0), (380.0, 405.0)],
        vec![(620.0, 405.0), (880.0, 405.0)],
    ];
    (l, strokes)
}

#[test]
fn the_lines_in_any_order_and_any_worker_count_give_the_same_blocks() {
    let world = positive_world();
    let (mut l, strokes) = town();
    let (store, today) = store_of(&mut l, world);
    let strokes: Vec<&[(f64, f64)]> = strokes.iter().map(|s| &s[..]).collect();
    let lines = houses(world, &strokes);
    let made = zoned(&store, &today, &lines);
    assert!(made.blocks.len() >= 3, "{}", made.blocks.len());
    // the same lines put in in the opposite order, under their own ids
    let mut reversed = FrontageLines::with_counter(world, lines.next_id());
    for line in lines.iter().collect::<Vec<_>>().into_iter().rev() {
        reversed.restore(line.clone()).expect("restored");
    }
    assert_eq!(store.zoned_blocks(&reversed, &[]), made);
    for workers in [1, 8] {
        let pool =
            (rayon::ThreadPoolBuilder::new().num_threads(workers).build()).expect("a worker pool");
        assert_eq!(
            pool.install(|| store.zoned_blocks(&lines, &[])),
            made,
            "{workers}"
        );
    }
}

#[test]
fn a_zoning_over_the_bound_falls_back_to_todays_maker_on_the_zoned_curb() {
    // a street of 1.4 km zoned whole on its north side: a part over the bound, parted at the
    // cell lines exactly as today's maker parts the land of the whole curb
    let world = positive_world();
    let (store, today) = store_of(&mut lone_road((100.0, 200.0), (1500.0, 200.0)), world);
    const _: () = assert!(1_400_000 > ZONED_BLOCK_BOUND_MM);
    let lines = houses(world, &[&[(100.0, 205.0), (1500.0, 205.0)]]);
    let made = zoned(&store, &today, &lines);
    assert_eq!(made.counters.parted, 1);
    let north: Vec<RoadBlock> = (today.blocks.iter())
        .filter(|b| world_outline(b)[0][1] >= 205_000)
        .cloned()
        .collect();
    assert_eq!(north.len(), 3);
    assert_eq!(made.blocks, north);
    let mut keys: Vec<u64> = north.iter().map(|b| b.input.key).collect();
    keys.sort_unstable();
    assert_eq!(made.parted, keys);
}

#[test]
fn the_fall_back_keeps_a_corners_land_across_a_line_as_todays_maker() {
    // round CL2's cross with its junction 61 m west of the line x = 512 (section 3.5, worked
    // example 8), its roads 1.6 km long: the north-east quadrant zoned whole is over the bound,
    // and its corner's land across the line goes to the corner's block (decision 51) as today
    let world = positive_world();
    let mut l = Layout::new();
    for (id, (x, z)) in [(451.0, 100.0), (451.0, 1600.0), (200.0, 400.0), (1600.0, 400.0)]
        .into_iter()
        .enumerate()
    {
        l.node(id as u32, x, z);
    }
    l.node(4, 451.0, 400.0);
    for (a, b) in [(0, 4), (4, 1), (2, 4), (4, 3)] {
        l.road(a, b);
    }
    let (store, today) = store_of(&mut l, world);
    let lines = houses(
        world,
        &[&[(456.0, 405.0), (1600.0, 405.0)], &[(456.0, 1600.0), (456.0, 405.0)]],
    );
    let made = zoned(&store, &today, &lines);
    assert_eq!(made.counters.parted, 1);
    let quadrant: Vec<RoadBlock> = (today.blocks.iter())
        .filter(|b| {
            let o = world_outline(b);
            o.iter().all(|p| p[0] >= 455_000 && p[1] >= 404_000)
        })
        .cloned()
        .collect();
    let corner = (quadrant.iter())
        .find(|b| point_in_polygon(&world_outline(b), [514_000, 420_000]) == Place::Inside)
        .expect("today's corner block holds its land across the line");
    assert_eq!(corner.land, BlockLand::Large { cell: (0, 0) });
    assert_eq!(made.blocks, quadrant);
}
