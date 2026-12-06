// SPDX-License-Identifier: GPL-3.0-or-later

//! The gestures by coordinates (bar P9a-2): the disc, the drag, roads holding the brush and
//! the dead band, block fill and the stroke along a road side.

use super::super::super::land_use::LandUse;
use super::super::super::types::Point;
use super::super::{
    Brush, Paint, PaintRaster, RoadEdge, RoadbedLand, ScanScratch, TEXEL_MM, Texel, brush_changes,
    fill_changes, holds, stroke_changes, stroke_depth, trace,
};
use super::{hand_block, inside, layout_of, mm, texel_set, texels_of, world};
use std::collections::BTreeSet;

const HOUSES: Paint = Paint::Land(LandUse::ResidentialLow);
const SHOPS: Paint = Paint::Land(LandUse::CommercialLow);

// The texels whose centres lie within `radius` of the centre of `at`'s texel.
fn disc(at: Texel, radius: i64) -> BTreeSet<Texel> {
    let big = (radius / TEXEL_MM) as i32;
    let mut out = BTreeSet::new();
    for dj in -big..=big {
        for di in -big..=big {
            let d2 = i64::from(di * di + dj * dj) * TEXEL_MM * TEXEL_MM;
            if d2 <= radius * radius {
                out.insert([at[0] + di, at[1] + dj]);
            }
        }
    }
    out
}

#[test]
fn the_disc_holds_the_texel_centres_within_its_radius_at_three_radii() {
    let raster = PaintRaster::new(world());
    let mut roads: Vec<RoadEdge> = Vec::new();
    // a click inside texel (600, 700), off its centre
    let click = [1_201_300, 1_400_800];
    for (radius, count) in [(5_000, 21), (20_000, 317), (100_000, 7_845)] {
        let got = brush_changes(&raster, &mut roads, radius, HOUSES, &[click]);
        let want = disc([600, 700], radius);
        assert_eq!(texel_set(&got), want, "radius {radius}");
        assert_eq!(got.len(), count);
        assert!(got.iter().all(|c| c.old == Paint::None && c.new == HOUSES));
    }
    // the radius is held to 5 to 100 m
    let small = brush_changes(&raster, &mut roads, 1_000, HOUSES, &[click]);
    assert_eq!(small.len(), 21);
}

#[test]
fn a_segment_stamps_every_texel_it_touches_in_order() {
    let o = [0, 0];
    let mut cells = Vec::new();
    // along a row, inside it
    trace(o, [1_500, 1_000], [6_500, 1_000], &mut cells);
    assert_eq!(cells, [[0, 0], [1, 0], [2, 0], [3, 0]]);
    // backwards
    trace(o, [6_500, 1_000], [1_500, 1_000], &mut cells);
    assert_eq!(cells, [[3, 0], [2, 0], [1, 0], [0, 0]]);
    // on a texel line: both rows
    trace(o, [1_500, 2_000], [3_500, 2_000], &mut cells);
    assert_eq!(cells, [[0, 0], [0, 1], [1, 0], [1, 1]]);
    // through a texel corner on the diagonal: the four texels round the corner
    trace(o, [1_000, 1_000], [3_000, 3_000], &mut cells);
    assert_eq!(cells, [[0, 0], [0, 1], [1, 0], [1, 1]]);
    // a point holds one texel, or four on a corner
    trace(o, [2_500, 2_500], [2_500, 2_500], &mut cells);
    assert_eq!(cells, [[1, 1]]);
    trace(o, [2_000, 2_000], [2_000, 2_000], &mut cells);
    assert_eq!(cells, [[0, 0], [0, 1], [1, 0], [1, 1]]);
    // steep: by rows along y, then columns
    trace(o, [1_000, 1_000], [1_900, 7_000], &mut cells);
    assert_eq!(cells, [[0, 0], [0, 1], [0, 2], [0, 3]]);
}

#[test]
fn a_drag_gives_the_same_texels_at_two_sampling_rates() {
    let raster = PaintRaster::new(world());
    let mut roads: Vec<RoadEdge> = Vec::new();
    // straight lines whose samples lie on them exactly: a slanted one, one along a texel line
    // and one through texel corners
    let lines: [(Point, Point, i64); 3] = [
        ([300_503, 401_777], [3_000, 1_000], 60),
        ([200_000, 300_000], [0, 1_000], 90),
        ([200_000, 200_000], [2_000, 2_000], 40),
    ];
    for (start, step, steps) in lines {
        let at = |k: i64| [start[0] + k * step[0], start[1] + k * step[1]];
        for radius in [5_000, 20_000] {
            let every: Vec<Point> = (0..=steps).map(at).collect();
            let sparse: Vec<Point> = (0..=steps)
                .filter(|k| k % 7 == 0 || *k == steps)
                .map(at)
                .collect();
            let ends = [at(0), at(steps)];
            let want = texel_set(&brush_changes(&raster, &mut roads, radius, SHOPS, &every));
            for samples in [&sparse[..], &ends[..]] {
                let got = brush_changes(&raster, &mut roads, radius, SHOPS, samples);
                assert_eq!(
                    texel_set(&got),
                    want,
                    "line from {start:?}, radius {radius}"
                );
            }
            // the union of the discs on the stamps: every texel within the radius of the line
            // is painted
            let mut cells = Vec::new();
            trace(raster.world().origin, at(0), at(steps), &mut cells);
            let union: BTreeSet<Texel> = (cells.iter()).flat_map(|&c| disc(c, radius)).collect();
            assert_eq!(want, union);
        }
    }
}

// A road 10 m wide along z = 1,000 m from x = 900 m to 1,100 m, its land's edge round it
// counter-clockwise (the road on the left).
fn road_across() -> Vec<RoadEdge> {
    let ring = [
        [900_000, 995_000],
        [1_100_000, 995_000],
        [1_100_000, 1_005_000],
        [900_000, 1_005_000],
    ];
    (0..4).map(|k| [ring[k], ring[(k + 1) % 4]]).collect()
}

#[test]
fn a_road_between_cursor_and_texel_holds_the_brush() {
    let mut raster = PaintRaster::new(world());
    let mut roads = road_across();
    // paint already under the road stays as it is
    for i in 490..510 {
        for j in 497..503 {
            raster.set([i, j], Paint::Park);
        }
    }
    let at = [1_000_300, 1_012_300];
    let got = brush_changes(&raster, &mut roads, 20_000, HOUSES, &[at]);
    let centre = raster.texel_at(at).unwrap();
    let want: BTreeSet<Texel> = disc(centre, 20_000)
        .into_iter()
        .filter(|&t| raster.centre(t)[1] > 1_005_000)
        .collect();
    assert_eq!(texel_set(&got), want);
    assert!(got.iter().all(|c| c.old == Paint::None));
    // the cursor on the road paints nothing, and erasing there leaves the paint under it
    for value in [HOUSES, Paint::None] {
        let on_road = brush_changes(&raster, &mut roads, 20_000, value, &[mm(1000.3, 1001.3)]);
        assert!(on_road.is_empty());
    }
    // a brush wider than the road, beside it, takes nothing from under it either
    let erase = brush_changes(
        &raster,
        &mut roads,
        30_000,
        Paint::None,
        &[mm(1000.3, 1007.3)],
    );
    assert!(
        erase.is_empty(),
        "under the road is park only, and it stays"
    );
}

#[test]
fn after_crossing_a_road_the_brush_waits_out_the_dead_band() {
    let raster = PaintRaster::new(world());
    let mut roads = road_across();
    let south = |changes: &[super::super::TexelChange]| {
        changes
            .iter()
            .filter(|c| raster.centre(c.texel)[1] < 995_000)
            .count()
    };
    // from 20 m north of the road across it to 2.7 m past its far edge: nothing to the south
    let mut brush = Brush::new(5_000, HOUSES);
    for at in [mm(1000.301, 1020.301), mm(1000.301, 992.301)] {
        brush.extend(&raster, &mut roads, at);
    }
    assert!(!brush.changes().is_empty());
    assert_eq!(south(brush.changes()), 0);
    // on to 6.7 m past it: the stamp at 6 m paints, and so do those after it
    brush.extend(&raster, &mut roads, mm(1000.301, 988.301));
    let painted = texel_set(brush.changes());
    assert!(painted.contains(&raster.texel_at(mm(1001.0, 989.0)).unwrap()));
    assert!(painted.contains(&raster.texel_at(mm(1001.0, 993.0)).unwrap()));
    // the stamp at 4 m past the edge painted nothing: its disc reached 3 m past the edge
    assert!(!painted.contains(&raster.texel_at(mm(1005.0, 993.0)).unwrap()));
    assert!(south(brush.changes()) > 0);

    // a drag that touches the road and comes back on its own side keeps painting by the curb
    let mut brush = Brush::new(5_000, HOUSES);
    for at in [
        mm(1000.301, 1008.301),
        mm(1000.301, 1003.301),
        mm(1010.301, 1007.301),
    ] {
        brush.extend(&raster, &mut roads, at);
    }
    let painted = texel_set(brush.changes());
    assert!(painted.contains(&raster.texel_at(mm(1011.0, 1009.0)).unwrap()));
    assert_eq!(south(brush.changes()), 0);
}

#[test]
fn a_brush_through_real_roads_paints_one_side() {
    // a straight street along z = 300 m, from x = 100 to 500 m
    let built = layout_of(&[(1, 100.0, 300.0), (2, 500.0, 300.0)], &[(1, 2)]).build();
    let raster = PaintRaster::new(world());
    let mut roads = RoadbedLand::new(&built.roadbed);
    let got = brush_changes(&raster, &mut roads, 20_000, HOUSES, &[mm(300.3, 310.3)]);
    // the road's land reaches 5 m from its centre line
    assert!(!got.is_empty());
    for c in &got {
        assert!(raster.centre(c.texel)[1] > 305_000, "{:?}", c.texel);
    }
    let centre = raster.texel_at(mm(300.3, 310.3)).unwrap();
    let north = disc(centre, 20_000)
        .into_iter()
        .filter(|&t| raster.centre(t)[1] > 305_001)
        .count();
    assert_eq!(got.len(), north);
}

// The texels of `block` that a fill of `value` over `raster` must write.
fn fill_set(raster: &PaintRaster, block: &super::RoadBlock, value: Paint) -> BTreeSet<Texel> {
    texels_of(raster, block)
        .into_iter()
        .filter(|&t| {
            let old = raster.get(t);
            !old.kept_by_fill() && old != value
        })
        .collect()
}

#[test]
fn block_fill_paints_the_block_and_never_keep_empty_or_park() {
    // a convex block (an octagon) and a block with a notch, at another origin
    let convex = hand_block(
        1,
        [512_000, 512_000],
        &[
            [3_000, 10_000],
            [10_000, 3_000],
            [60_000, 3_000],
            [67_000, 10_000],
            [67_000, 50_000],
            [60_000, 57_000],
            [10_000, 57_000],
            [3_000, 50_000],
        ],
        &[1, 3, 5, 7],
    );
    let notch = hand_block(
        2,
        [512_000, 0],
        &[
            [3_000, 3_000],
            [93_000, 3_000],
            [93_000, 63_000],
            [60_300, 63_000],
            [60_300, 23_700],
            [33_100, 23_700],
            [33_100, 63_000],
            [3_000, 63_000],
        ],
        &[0],
    );
    let mut raster = PaintRaster::new(world());
    // reserves inside both blocks, and paint beside them
    for t in [[260, 260], [270, 280], [261, 10], [290, 12]] {
        raster.set(t, Paint::KeepEmpty);
    }
    raster.set([265, 265], Paint::Park);
    raster.set([262, 263], SHOPS);
    raster.set([255, 270], SHOPS);
    let blocks = [&convex, &notch];
    let mut out = Vec::new();
    let mut scratch = ScanScratch::default();
    for (block, count) in [(&convex, 836), (&notch, 1_101)] {
        let click = inside(&raster, block);
        fill_changes(&raster, &blocks, click, HOUSES, &mut scratch, &mut out);
        let want = fill_set(&raster, block, HOUSES);
        assert_eq!(texel_set(&out), want);
        assert_eq!(out.len(), count);
        for c in &out {
            let p = raster.centre(c.texel);
            assert!(holds(
                &block.input.outline,
                [p[0] - block.origin[0], p[1] - block.origin[1]]
            ));
            assert!(!c.old.kept_by_fill());
        }
    }
    // the shops inside the octagon are painted over; the texel beside it is not
    fill_changes(
        &raster,
        &blocks,
        inside(&raster, &convex),
        HOUSES,
        &mut scratch,
        &mut out,
    );
    assert!(out.iter().any(|c| c.texel == [262, 263] && c.old == SHOPS));
    assert!(out.iter().all(|c| c.texel != [255, 270]));
    // in the notch, and on the road beside a block, nothing
    for click in [
        [512_000 + 45_000, 40_000],
        [512_000 + 1_000, 512_000 + 30_000],
    ] {
        fill_changes(&raster, &blocks, click, HOUSES, &mut scratch, &mut out);
        assert!(out.is_empty(), "{click:?}");
    }
}

#[test]
fn block_fill_on_large_land() {
    // a street alone: the land beside it is large land within the reach, cut by the cell line
    let built = layout_of(&[(1, 300.0, 300.0), (2, 700.0, 300.0)], &[(1, 2)]).build();
    let large: Vec<&super::RoadBlock> = built
        .blocks
        .blocks
        .iter()
        .filter(|b| matches!(b.land, super::BlockLand::Large { .. }))
        .collect();
    assert!(large.len() >= 2);
    let raster = PaintRaster::new(world());
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for block in &large {
        let click = inside(&raster, block);
        fill_changes(
            &raster,
            &built.refs(),
            click,
            SHOPS,
            &mut ScanScratch::default(),
            &mut out,
        );
        let got = texel_set(&out);
        assert_eq!(got, texels_of(&raster, block));
        assert!(got.is_disjoint(&seen), "no texel is in two blocks");
        seen.extend(got);
    }
    // nothing under the road beside its straight stretch: no centre nearer than 5 m to its
    // line; a centre on the curb line itself is on the lower edge of the block north of it,
    // which holds it by the half-open rule
    assert!(seen.iter().all(|&t| {
        let c = raster.centre(t);
        c[0] < 310_000 || c[0] > 690_000 || (c[1] - 300_000).abs() >= 5_000
    }));
    let on_curb = |y: i64| {
        seen.iter()
            .any(|&t| raster.centre(t)[1] == y && raster.centre(t)[0] == 401_000)
    };
    assert!(on_curb(305_000) && !on_curb(295_000));
}

#[test]
fn the_stroke_paints_a_band_beside_the_curb_clipped_to_the_block() {
    let raster = PaintRaster::new(world());
    assert_eq!(stroke_depth(HOUSES), 18_000);
    assert_eq!(stroke_depth(Paint::None), 32_500);
    // 100 m by 60 m, a street along the bottom
    let deep = hand_block(
        1,
        [0, 0],
        &[
            [10_000, 10_000],
            [110_000, 10_000],
            [110_000, 70_000],
            [10_000, 70_000],
        ],
        &[0],
    );
    // the same, 12 m deep
    let shallow = hand_block(
        2,
        [0, 200_000],
        &[
            [10_000, 10_000],
            [110_000, 10_000],
            [110_000, 22_000],
            [10_000, 22_000],
        ],
        &[0],
    );
    let band = |x0: i64, x1: i64, depth: i64, oy: i64| -> BTreeSet<Texel> {
        let mut out = BTreeSet::new();
        for i in 0..60 {
            for j in 0..200 {
                let c = raster.centre([i, j]);
                let (x, y) = (c[0], c[1] - oy);
                if x >= x0 && x <= x1 && y >= 10_000 && y <= 10_000 + depth && y < 70_000 {
                    out.insert([i, j]);
                }
            }
        }
        out
    };
    let got = stroke_changes(
        &raster,
        &[&deep],
        [30_300, 12_300],
        [80_300, 14_300],
        HOUSES,
    );
    assert_eq!(texel_set(&got), band(30_300, 80_300, 18_000, 0));
    assert_eq!(got.len(), 25 * 9);
    // dragged back past the press: the stretch is the other way
    let got = stroke_changes(
        &raster,
        &[&deep],
        [30_300, 12_300],
        [20_300, 40_300],
        HOUSES,
    );
    assert_eq!(texel_set(&got), band(20_300, 30_300, 18_000, 0));
    // clipped to the block: 12 m deep, six rows
    let got = stroke_changes(
        &raster,
        &[&shallow],
        [30_300, 212_300],
        [80_300, 214_300],
        HOUSES,
    );
    assert_eq!(got.len(), 25 * 6);
    // a press in no block paints nothing
    assert!(stroke_changes(&raster, &[&deep], [5_000, 5_000], [80_300, 14_300], HOUSES).is_empty());

    // a curb that bends away from the land: the wedge between the two edges' bands is painted
    let bent = hand_block(
        3,
        [0, 400_000],
        &[
            [10_000, 10_000],
            [60_000, 10_000],
            [110_000, 0],
            [110_000, 60_000],
            [10_000, 60_000],
        ],
        &[0, 1],
    );
    let got = texel_set(&stroke_changes(
        &raster,
        &[&bent],
        [20_300, 412_300],
        [100_300, 404_300],
        HOUSES,
    ));
    assert!(got.contains(&raster.texel_at([61_000, 417_000]).unwrap()));
    assert!(!got.contains(&raster.texel_at([61_000, 429_000]).unwrap()));
}
