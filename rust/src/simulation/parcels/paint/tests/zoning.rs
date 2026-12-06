// SPDX-License-Identifier: GPL-3.0-or-later

//! The two-land-use rule (bar P9a-4): the majority, its tie and the values it does not count;
//! land uses that share a profile; each parcel's land use by its building rectangle's centre;
//! and built parcels of one method standing in a block cut by the other.

use super::super::super::check::{Violations, check_parcels, frontage_flags};
use super::super::super::fixtures::test_blocks;
use super::super::super::generate::{Rng, generated_block};
use super::super::super::hash::mix;
use super::super::super::land_use::LandUse;
use super::super::super::rect::{RectScratch, rect_fit};
use super::super::super::slab_check;
use super::super::super::types::{Block, BuiltParcel, ParcelKind, Point};
use super::super::{
    PAINT_VALUES, Paint, PaintCounters, PaintCounts, PaintRaster, ScanScratch, count_block,
    cut_painted, fill_changes,
};
use super::{RoadBlock, four_streets, road_block_of, texels_of, world};

fn counts(pairs: &[(Paint, u32)]) -> PaintCounts {
    let mut c = PaintCounts {
        texels: [0; PAINT_VALUES],
    };
    for &(v, n) in pairs {
        c.texels[usize::from(v.code())] = n;
    }
    c
}

#[test]
fn the_majority_its_tie_and_the_values_it_does_not_count() {
    use LandUse::*;
    let l = Paint::Land;
    assert_eq!(counts(&[]).majority(), None);
    assert_eq!(
        counts(&[
            (Paint::None, 900),
            (Paint::KeepEmpty, 50),
            (Paint::Park, 70)
        ])
        .majority(),
        None
    );
    assert_eq!(
        counts(&[
            (Paint::None, 900),
            (Paint::Park, 100),
            (l(CommercialLow), 3)
        ])
        .majority(),
        Some(CommercialLow)
    );
    // a tie goes to the lower id
    assert_eq!(
        counts(&[(l(ResidentialMedium), 10), (l(ResidentialLow), 10)]).majority(),
        Some(ResidentialLow)
    );
    assert_eq!(
        counts(&[
            (l(IndustrialHigh), 7),
            (l(IndustrialLow), 7),
            (l(CommercialHigh), 6)
        ])
        .majority(),
        Some(IndustrialLow)
    );
    // land uses are counted apart, also when two share a profile
    assert_eq!(
        counts(&[
            (l(ResidentialLow), 5),
            (l(ResidentialMedium), 4),
            (l(CommercialLow), 6)
        ])
        .majority(),
        Some(CommercialLow)
    );
}

// Writes every change of a fill of `value` over `block`.
fn fill(raster: &mut PaintRaster, block: &RoadBlock, value: Paint) {
    let mut out = Vec::new();
    let click = super::inside(raster, block);
    fill_changes(
        raster,
        &[block],
        click,
        value,
        &mut ScanScratch::default(),
        &mut out,
    );
    for c in out {
        raster.set(c.texel, c.new);
    }
}

fn count(raster: &PaintRaster, block: &RoadBlock) -> PaintCounts {
    count_block(
        raster,
        block,
        &mut ScanScratch::default(),
        &mut PaintCounters::default(),
    )
}

#[test]
fn each_parcel_takes_the_land_use_at_its_rectangles_centre() {
    let built = four_streets().build();
    let road_block = built
        .blocks
        .blocks
        .iter()
        .find(|b| b.land == super::BlockLand::Closed)
        .expect("the closed block");
    let block = Block::new(&road_block.input).unwrap();
    let low = Paint::Land(LandUse::ResidentialLow);
    let medium = Paint::Land(LandUse::ResidentialMedium);
    // west of x = `line` residential low, east of it medium; the line is a texel line
    let painted = |line: i64| {
        let mut raster = PaintRaster::new(world());
        for t in texels_of(&raster, road_block) {
            let v = if raster.centre(t)[0] < line {
                low
            } else {
                medium
            };
            raster.set(t, v);
        }
        raster
    };
    let (west, east) = (painted(170_000), painted(150_000));
    let (cw, ce) = (count(&west, road_block), count(&east, road_block));
    assert_eq!(
        (cw.majority(), ce.majority()),
        (
            Some(LandUse::ResidentialLow),
            Some(LandUse::ResidentialMedium)
        )
    );
    assert_eq!(
        cw.of(low) + cw.of(medium),
        texels_of(&west, road_block).len() as u32
    );
    let a = cut_painted(&west, road_block.origin, &block, &cw).unwrap();
    let b = cut_painted(&east, road_block.origin, &block, &ce).unwrap();
    // the two land uses share the houses' profile: the majority changed and the cut did not
    assert_eq!(a.parcels, b.parcels);
    assert!(a.parcels.len() >= 8, "{}", a.parcels.len());
    // each parcel is zoned by the side of the line its rectangle's centre is on, an exact
    // fraction compared with the line here
    let profile = LandUse::ResidentialLow.profile_in_force();
    let (mut flags, mut scratch) = (Vec::new(), RectScratch::default());
    let mut sides = [0; 2];
    for (k, p) in a.parcels.iter().enumerate() {
        assert_ne!(p.kind, ParcelKind::DeadEnd);
        frontage_flags(&block, &p.polygon, &mut flags);
        let rect = rect_fit(
            &p.polygon,
            &flags,
            profile.rect_width,
            profile.rect_depth,
            &mut scratch,
        )
        .expect("every parcel holds its rectangle");
        let (num, den) = rect.centre();
        let x = |line: i64| num[0] < (i128::from(line - road_block.origin[0])) * den;
        let want = |line: i64| {
            Some(if x(line) {
                LandUse::ResidentialLow
            } else {
                LandUse::ResidentialMedium
            })
        };
        assert_eq!(a.zoned[k], want(170_000), "parcel {k}");
        assert_eq!(b.zoned[k], want(150_000), "parcel {k}");
        sides[usize::from(x(170_000))] += 1;
    }
    assert!(sides[0] > 0 && sides[1] > 0, "{sides:?}");
    // a parcel whose rectangle's centre is kept empty is not zoned; the others keep theirs
    let mut reserved = west.clone();
    let rect_texel = |raster: &PaintRaster, k: usize| {
        super::super::rect_centre_texel(
            raster,
            road_block.origin,
            &block,
            (profile.rect_width, profile.rect_depth),
            &a.parcels[k],
            &mut Vec::new(),
            &mut RectScratch::default(),
        )
        .unwrap()
    };
    reserved.set(rect_texel(&west, 0), Paint::KeepEmpty);
    let c = cut_painted(
        &reserved,
        road_block.origin,
        &block,
        &count(&reserved, road_block),
    )
    .unwrap();
    assert_eq!(c.zoned[0], None);
    assert_eq!(c.zoned[1..], a.zoned[1..]);
}

// Cuts `block` painted with `first`, builds a third of its parcels, paints it with `second`
// and cuts it again: both checks clean and the built parcels byte for byte. Returns the counts
// of parcels in the two cuts and of built parcels.
fn switch(block: &Block, first: LandUse, second: LandUse) -> [usize; 3] {
    let lo = block
        .outline()
        .iter()
        .fold([i64::MAX; 2], |m, p| [m[0].min(p[0]), m[1].min(p[1])]);
    let origin: Point = [1_000_000 - lo[0], 1_000_000 - lo[1]];
    let mut raster = PaintRaster::new(world());
    let plain = road_block_of(block, origin, vec![]);
    fill(&mut raster, &plain, Paint::Land(first));
    let c = count(&raster, &plain);
    assert_eq!(c.majority(), Some(first));
    let a = cut_painted(&raster, origin, block, &c).unwrap();
    assert!(a.zoned.iter().all(|z| *z == Some(first)));
    let built: Vec<BuiltParcel> = (a.parcels.iter().enumerate())
        .filter(|(i, _)| mix(block.key() ^ *i as u64).is_multiple_of(3))
        .map(|(_, p)| BuiltParcel {
            polygon: p.polygon.clone(),
        })
        .collect();
    let with_built = road_block_of(block, origin, built.clone());
    let block2 = Block::new(&with_built.input).unwrap();
    fill(&mut raster, &with_built, Paint::Land(second));
    let c = count(&raster, &with_built);
    assert_eq!(c.majority(), Some(second));
    let b = cut_painted(&raster, origin, &block2, &c).unwrap();
    let name = format!("block {:x}, {first:?} then {second:?}", block.key());
    let v = check_parcels(&block2, &second.profile_in_force(), &b.parcels);
    assert_eq!(v, Violations::default(), "{name}");
    let s = slab_check::check_block(block2.outline(), b.parcels.iter().map(|p| &p.polygon[..]));
    assert!(s.is_clean(), "{name}: {s:?}");
    let kept: Vec<&Vec<Point>> = (b.parcels.iter())
        .filter(|p| p.kind == ParcelKind::Built)
        .map(|p| &p.polygon)
        .collect();
    assert_eq!(
        kept,
        built.iter().map(|p| &p.polygon).collect::<Vec<_>>(),
        "{name}"
    );
    assert!(
        b.zoned
            .iter()
            .zip(&b.parcels)
            .all(|(z, p)| p.kind == ParcelKind::Built || *z == Some(second))
    );
    [a.parcels.len(), b.parcels.len() - built.len(), built.len()]
}

#[test]
fn built_parcels_of_one_method_stand_in_a_block_cut_by_the_other() {
    use LandUse::*;
    // section 13, item 7: the strips' built parcels under the box split and the other way,
    // on the test blocks (every fifth) and on thirty generated blocks
    let pairs = [
        (ResidentialLow, CommercialLow),
        (CommercialLow, ResidentialMedium),
        (ResidentialMedium, IndustrialLow),
        (ResidentialHigh, ResidentialLow),
    ];
    let mut totals = [0; 3];
    let mut blocks: Vec<Block> = (test_blocks().iter().step_by(5))
        .filter_map(|t| t.block().ok())
        .collect();
    let mut seeds = 0;
    while blocks.len() < 90 {
        let mut r = Rng::for_case(0x9A_04, seeds);
        seeds += 1;
        if let Some(raw) = generated_block(&mut r)
            && let Ok(b) = raw.to_block(mix(seeds))
        {
            blocks.push(b);
        }
    }
    for (index, block) in blocks.iter().enumerate() {
        let (first, second) = pairs[index % pairs.len()];
        let got = switch(block, first, second);
        for (t, g) in totals.iter_mut().zip(got) {
            *t += g;
        }
    }
    // parcels of the first cuts, free parcels of the second, built parcels: 90 blocks
    assert_eq!(totals, [780, 464, 264]);
}
