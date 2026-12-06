// SPDX-License-Identifier: GPL-3.0-or-later

//! Paint on real blocks (bar P9a-5) and the cost of counting again (bar P9a-6): blocks made
//! from roads by the block maker, filled with each land use and cut; one brush stroke in one
//! block of a short and a long town.

use super::super::super::check::{Violations, check_parcels};
use super::super::super::land_use::LandUse;
use super::super::super::slab_check;
use super::super::super::types::{Block, ParcelKind};
use super::super::{
    Paint, PaintCounters, PaintRaster, RoadbedLand, ScanScratch, blocks_to_count, brush_changes,
    count_block, cut_painted, fill_changes,
};
use super::{
    Built, ChunkIndex, Layout, four_streets, grid_town, inside, lone_road_in_a_block, mm, row_town,
    world,
};

/// Ring radii of [`bends_town`] in metres.
const TOWN_RINGS: [f64; 4] = [110.0, 190.0, 270.0, 350.0];
/// Radial streets of [`bends_town`]: one every 30 degrees, the first at 7 degrees.
const TOWN_RADIALS: u32 = 12;
/// The town's centre in metres: off the world's cell lines (here at 1,024 m and 1,536 m), so
/// that they cut its land askew.
const TOWN_CENTRE: [f64; 2] = [1_061.0, 1_001.0];

// The point at `radius` metres and `degrees` from the town's centre.
fn town_point(radius: f64, degrees: f64) -> (f64, f64) {
    let (sin, cos) = degrees.to_radians().sin_cos();
    (TOWN_CENTRE[0] + radius * cos, TOWN_CENTRE[1] + radius * sin)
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

/// The block maker's town with bends (`blocks/tests/split.rs`, private to its tests, so built
/// here again the same way, moved into a positive world): four ring streets drawn in steps of
/// at most 4 m, twelve radial streets with kinks and swings, five dead ends, a curved road alone
/// in the middle, and large land round it cut by the cell lines.
fn bends_town() -> Layout {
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
    for (ring, &radius) in TOWN_RINGS.iter().enumerate() {
        for radial in 0..TOWN_RADIALS {
            let (from, to) = (degrees(radial), degrees(radial + 1));
            let (a, b) = (node_at(ring, radial), node_at(ring, radial + 1));
            if ring == 1 && radial % 3 == 1 {
                let middle = (from + to) / 2.0;
                let split = add(&mut l, town_point(radius, middle));
                let end = add(&mut l, town_point(radius - 35.0, middle));
                l.road_through(a, split, &arc_between(radius, from, middle));
                l.road_through(split, b, &arc_between(radius, middle, to));
                l.road(split, end);
            } else {
                l.road_through(a, b, &arc_between(radius, from, to));
            }
        }
    }
    for band in 0..TOWN_RINGS.len() - 1 {
        let (inner, outer) = (TOWN_RINGS[band], TOWN_RINGS[band + 1]);
        for radial in 0..TOWN_RADIALS {
            let (a, b) = (node_at(band, radial), node_at(band + 1, radial));
            let at = degrees(radial);
            match (band, radial % 2) {
                (1, 1) => {
                    let between: Vec<(f64, f64)> = (1..20)
                        .map(|i| {
                            let t = f64::from(i) / 20.0;
                            let radius = inner + (outer - inner) * t;
                            let swing = 8.0 * (std::f64::consts::PI * t).sin().powi(2);
                            town_point(radius, at + (swing / radius).to_degrees())
                        })
                        .collect();
                    l.road_through(a, b, &between);
                }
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
    let end = add(&mut l, town_point(TOWN_RINGS[0] - 50.0, degrees(9)));
    l.road(node_at(0, 9), end);
    let (first, last) = (
        add(&mut l, town_point(50.0, 20.0)),
        add(&mut l, town_point(50.0, 160.0)),
    );
    l.road_through(first, last, &arc_between(50.0, 20.0, 160.0));
    l
}

// Fills every block of a layout with `u` and cuts each: both checks clean, every free parcel
// zoned with `u` or not at all. Returns (blocks cut, free parcels, zoned free parcels) for the
// closed blocks and for large land apart: large land's cut is being changed beside this round,
// so its counts are recorded in the contract and not pinned here.
fn fill_and_cut(built: &Built, u: LandUse) -> [[usize; 3]; 2] {
    let mut raster = PaintRaster::new(world());
    let blocks = built.refs();
    let mut scratch = ScanScratch::default();
    let mut out = Vec::new();
    for block in &blocks {
        fill_changes(
            &raster,
            &blocks,
            inside(&raster, block),
            Paint::Land(u),
            &mut scratch,
            &mut out,
        );
        assert!(!out.is_empty());
        for c in &out {
            raster.set(c.texel, c.new);
        }
    }
    let mut counters = PaintCounters::default();
    let mut totals = [[0; 3]; 2];
    for road_block in &blocks {
        let totals = &mut totals[usize::from(road_block.land != super::BlockLand::Closed)];
        let counts = count_block(&raster, road_block, &mut scratch, &mut counters);
        assert_eq!(counts.majority(), Some(u));
        let block = Block::new(&road_block.input).unwrap();
        let cut = cut_painted(&raster, road_block, &counts).unwrap();
        let name = format!("{u:?} block {:?}", road_block.input.outline[0]);
        assert_eq!(
            check_parcels(&block, &u.profile_in_force(), &cut.parcels),
            Violations::default(),
            "{name}"
        );
        let s =
            slab_check::check_block(block.outline(), cut.parcels.iter().map(|p| &p.polygon[..]));
        assert!(s.is_clean(), "{name}: {s:?}");
        // and each block the split was given (the reach rule's roots under the box split)
        // against its own parcels
        for (r, root) in cut.roots.iter().enumerate() {
            let end = (cut.roots.get(r + 1)).map_or(cut.free, |next| next.first) as usize;
            let parcels = &cut.parcels[root.first as usize..end];
            let v = check_parcels(&root.block, &u.profile_in_force(), parcels);
            assert_eq!(v, Violations::default(), "{name} root {r}");
            let polygons = parcels.iter().map(|p| &p.polygon[..]);
            let s = slab_check::check_block(root.block.outline(), polygons);
            assert!(s.is_clean(), "{name} root {r}: {s:?}");
        }
        for (p, z) in cut.parcels.iter().zip(&cut.zoned) {
            assert_ne!(p.kind, ParcelKind::Built);
            assert!(z.is_none() || *z == Some(u), "{name}");
            totals[1] += 1;
            totals[2] += usize::from(z.is_some());
        }
        totals[0] += 1;
    }
    assert_eq!(counters.blocks_counted, blocks.len() as u64);
    totals
}

#[test]
fn every_block_of_three_layouts_filled_with_each_land_use_and_cut() {
    let mut record = Vec::new();
    for layout in [four_streets(), grid_town(), lone_road_in_a_block()] {
        let built = layout.build();
        for u in LandUse::ALL {
            let [closed, large] = fill_and_cut(&built, u);
            assert_eq!(
                large[1], large[2],
                "every free parcel of large land is zoned"
            );
            record.push([closed, large]);
        }
    }
    // the closed blocks' (blocks, free parcels, zoned parcels), per land use in id order:
    // residential low and medium share the houses' cut, residential high and commercial medium
    // and high the city centre's, the three industrial land uses industry's
    let closed: Vec<[usize; 3]> = record.iter().map(|r| r[0]).collect();
    let per_use =
        |houses: [usize; 3], city: [usize; 3], shops: [usize; 3], industry: [usize; 3]| {
            [
                houses, houses, city, shops, city, city, industry, industry, industry,
            ]
        };
    let mut want = Vec::new();
    want.extend(per_use([1, 8, 8], [1, 6, 6], [1, 3, 3], [1, 3, 3]));
    want.extend(per_use([4, 30, 30], [4, 21, 21], [4, 13, 13], [4, 15, 15]));
    want.extend(per_use([2, 8, 8], [2, 7, 7], [2, 4, 4], [2, 4, 4]));
    assert_eq!(closed, want);
}

#[test]
fn every_block_of_the_town_with_bends_filled_with_each_land_use_and_cut() {
    let built = bends_town().build();
    let record: Vec<[[usize; 3]; 2]> = LandUse::ALL
        .iter()
        .map(|&u| fill_and_cut(&built, u))
        .collect();
    let closed: Vec<[usize; 3]> = record.iter().map(|r| r[0]).collect();
    // Since round W2 the paint's cut gives a deep closed block under the box split its roots
    // (section 3.10): 217, 121 and 161 parcels where the whole blocks gave 215, 118 and 158.
    let (houses, city, shops, industry) = (
        [38, 364, 364],
        [38, 217, 217],
        [38, 121, 121],
        [38, 161, 161],
    );
    assert_eq!(
        closed,
        [
            houses, houses, city, shops, city, city, industry, industry, industry
        ]
    );
    for r in &record {
        assert_eq!(r[1][1], r[1][2], "every free parcel of large land is zoned");
    }
}

// One brush stroke in the third block of a row town of `n` blocks: the changes, the brush's
// counters, the blocks to count again and the counters of finding and counting them.
fn stroke_in_a_row_town(n: u32) -> (usize, [u64; 3], Vec<u64>, PaintCounters, u64) {
    let built = row_town(n).build();
    let raster = PaintRaster::new(world());
    let mut roads = RoadbedLand::new(&built.roadbed);
    let path = [mm(330.3, 140.3), mm(350.1, 135.2), mm(370.7, 142.9)];
    let mut brush = super::super::Brush::new(12_000, Paint::Land(LandUse::CommercialLow));
    for &p in &path {
        brush.extend(&raster, &mut roads, p);
    }
    assert_eq!(
        brush.changes(),
        &brush_changes(
            &raster,
            &mut roads,
            12_000,
            Paint::Land(LandUse::CommercialLow),
            &path
        )[..]
    );
    let index = ChunkIndex::new(&world(), &built.blocks.blocks);
    let mut counters = PaintCounters::default();
    let mut keys = Vec::new();
    blocks_to_count(
        &raster,
        brush.changes(),
        &[],
        &index,
        &mut counters,
        &mut keys,
    );
    let mut scratch = ScanScratch::default();
    for &key in &keys {
        let block = (built.blocks.blocks.iter())
            .find(|b| b.input.key == key)
            .unwrap();
        count_block(&raster, block, &mut scratch, &mut counters);
    }
    // the stroke's block: the closed block between x = 300 and 400 m
    let third = (built.blocks.blocks.iter())
        .find(|b| {
            b.land == super::BlockLand::Closed && b.origin[0] + b.input.outline[0][0] == 305_000
        })
        .unwrap();
    let c = brush.counters();
    (
        brush.changes().len(),
        [c.stamps, c.floods, c.texels_reached],
        keys.iter()
            .map(|&k| u64::from(k == third.input.key))
            .collect(),
        counters,
        built.blocks.blocks.len() as u64,
    )
}

#[test]
fn counting_again_follows_the_edit_not_the_town() {
    let (short, long) = (stroke_in_a_row_town(8), stroke_in_a_row_town(16));
    // one block is counted again, the stroke's own, in both towns
    assert_eq!(short.2, [1]);
    // the same changes, brush work, lookups and counts in a town twice as long
    assert_eq!((short.0, short.1, short.3), (long.0, long.1, long.3));
    assert!(long.4 > short.4 + 7, "{} and {} blocks", short.4, long.4);
    assert_eq!(short.3.blocks_counted, 1);
    // nothing changed: nothing is looked at or counted
    let built = row_town(8).build();
    let index = ChunkIndex::new(&world(), &built.blocks.blocks);
    let mut counters = PaintCounters::default();
    let mut keys = vec![7];
    let raster = PaintRaster::new(world());
    blocks_to_count(&raster, &[], &[], &index, &mut counters, &mut keys);
    assert!(keys.is_empty());
    assert_eq!(counters, PaintCounters::default());
    // a block the roads changed is counted whatever the paint did
    blocks_to_count(&raster, &[], &[42, 9, 42], &index, &mut counters, &mut keys);
    assert_eq!(keys, [9, 42]);
}
