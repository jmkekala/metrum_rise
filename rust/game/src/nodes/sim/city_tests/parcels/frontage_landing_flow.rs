// SPDX-License-Identifier: GPL-3.0-or-later

//! `simulation::parcels::frontage::tests::landing_flow` in a whole city.

use crate::simulation::parcels::blocks::RoadBlock;
use crate::simulation::parcels::check::frontage_flags;
use crate::simulation::parcels::frontage::cut::{Cut, cut_block};
use crate::simulation::parcels::frontage::matching::BlockZoning;
use crate::simulation::parcels::frontage::tests::landing_flow_fixtures::{KIOSK, free_with};
use crate::simulation::parcels::geom::twice_area;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::lot::{LotScratch, landing_lot, lot_cut_stands, rest_in_parcels};
use crate::simulation::parcels::types::{Block, Parcel};

/// The lot function's reasons on real land: a kiosk's first landing on every shop parcel of the
/// town with bends, zoned whole for shops. Its curved streets give the reasons no hand-made
/// parcel above needs: the lot no parcel (a lot whose street bends off the frame), alongside
/// the rest; the building off its lot occurs on no set measured.
#[test]
fn a_kiosk_on_every_shop_parcel_of_the_town_with_bends() {
    use crate::simulation::parcels::lot::LotRefusal;
    let sets = crate::nodes::sim::city_tests::parcels::frontage_sweeps_fixtures::game_blocks();
    let (_, blocks) = (sets.iter())
        .find(|(name, _)| name.contains("bends"))
        .unwrap();
    let profile = LandUse::CommercialLow.profile_in_force();
    let (mut s, mut front) = (LotScratch::default(), Vec::new());
    let mut count = std::collections::BTreeMap::new();
    for b in &blocks.blocks {
        let zoning = crate::simulation::parcels::frontage::tests::sweeps_fixtures::zoning_by(b, |_, l| vec![(0, l, 2)]);
        let (Some(cut), Ok(whole)) = (cut_block(b, &zoning), Block::new(&b.input)) else {
            continue;
        };
        for p in &cut.parcels[..cut.free as usize] {
            frontage_flags(&whole, &p.polygon, &mut front);
            let got = landing_lot(&whole, &p.polygon, &front, &profile, KIOSK, &mut s);
            *count.entry(format!("{:?}", got.map(|_| ()))).or_insert(0) += 1;
        }
    }
    let n = |r: LotRefusal| {
        count
            .get(&format!("{:?}", Err::<(), _>(r)))
            .copied()
            .unwrap_or(0)
    };
    let got = [
        count.get("Ok(())").copied().unwrap_or(0),
        n(LotRefusal::NoRoom),
        n(LotRefusal::NotTwoPieces),
        n(LotRefusal::NotSquare),
        n(LotRefusal::RestNoParcel),
        n(LotRefusal::LotNoParcel),
        n(LotRefusal::BuildingOff),
    ];
    // a lot 33; no room 118, not two pieces 1, not square 7, the rest 9, the lot 1, off 0
    // (round S3's cut, test 7 of section 8.5, moved them from 173 parcels and 118, 1, 6, 12
    // and 3; round U2b's keys of a copy of open land, its runs' ends by their world points,
    // from 116, 1, 7, 11 and 3; the lots found stay 33). Round BG2: a corner parcel, zoned on
    // both streets here, takes its lot at its longer frontage, where it took it at the first run
    // after its smallest vertex: lots 45, no room 99, not square 9, the rest 14 (were 33, 118, 7
    // and 9)
    assert_eq!(got, [45, 99, 1, 9, 14, 1, 0], "{count:?}");
}

/// The lot function allocates nothing once its scratch has grown (`PARCEL-28` round P28b): a
/// kiosk's and a pharmacy's landing on every shop parcel of the town with bends, twice over;
/// every buffer of the scratch (the fits', the clip's, its two pieces', the lot's and the
/// rest's) keeps its address and capacity through the second pass, and the second pass gives
/// the first's results.
#[test]
fn the_lot_function_allocates_nothing_once_its_scratch_has_grown() {
    let sets = crate::nodes::sim::city_tests::parcels::frontage_sweeps_fixtures::game_blocks();
    let (_, blocks) = (sets.iter())
        .find(|(name, _)| name.contains("bends"))
        .unwrap();
    let profile = LandUse::CommercialLow.profile_in_force();
    let mut parcels = Vec::new();
    for b in &blocks.blocks {
        let zoning = crate::simulation::parcels::frontage::tests::sweeps_fixtures::zoning_by(b, |_, l| vec![(0, l, 2)]);
        let (Some(cut), Ok(whole)) = (cut_block(b, &zoning), Block::new(&b.input)) else {
            continue;
        };
        for p in &cut.parcels[..cut.free as usize] {
            let mut front = Vec::new();
            frontage_flags(&whole, &p.polygon, &mut front);
            parcels.push((whole.clone(), p.polygon.clone(), front));
        }
    }
    let mut s = LotScratch::default();
    let pass = |s: &mut LotScratch| {
        let mut got = Vec::new();
        for (whole, polygon, front) in &parcels {
            for need in [KIOSK, (31_030, 38_540)] {
                let at = landing_lot(whole, polygon, front, &profile, need, s);
                got.push((at, at.is_ok().then(|| (s.lot.clone(), s.rest.clone()))));
            }
        }
        got
    };
    let first = pass(&mut s);
    let marks = s.buffer_marks();
    assert_eq!(pass(&mut s), first);
    assert_eq!(s.buffer_marks(), marks);
    assert!(first.iter().filter(|(at, _)| at.is_ok()).count() > 0);
}

/// The early test of round UN3 (`docs/parcels.md` 20.33 point 10) is exact: on every free parcel
/// of the user's town (as zoned) and of the town with bends (zoned whole for houses, shops and
/// industry), for the pack's shops and factories, the smallest house, the two row houses and an
/// authored site's rectangle, the lot function with the early test gives what it gives without
/// it (the same result, lot and rest), and the early test refuses a share of the asks before any
/// fit.
#[test]
fn the_early_test_refuses_only_what_the_fit_refuses() {
    use crate::simulation::parcels::lot::{landing_lot_by_fit, lot_out_of_reach};
    
    let mut needs: Vec<(i64, i64)> = (crate::simulation::parcels::plot::shops::fixtures::pack_needs().into_iter())
        .chain(crate::simulation::parcels::plot::industry::fixtures::pack_needs())
        .map(|(_, w, d)| (w, d))
        .collect();
    needs.extend([(17_700, 21_440), (35_400, 27_400), (40_800, 29_600), (20_000, 30_000)]);
    let sets = crate::nodes::sim::city_tests::parcels::frontage_sweeps_fixtures::game_blocks();
    let (_, bends) = (sets.iter())
        .find(|(name, _)| name.contains("bends"))
        .unwrap();
    let mut blocks: Vec<(RoadBlock, BlockZoning)> = (crate::simulation::parcels::frontage::tests::review_fixtures::town().into_iter())
        .map(|t| (t.block, t.zoning))
        .collect();
    let patterns: [crate::simulation::parcels::frontage::tests::sweeps_fixtures::Pattern; 3] = [
        |_, l| vec![(0, l, 0)],
        |_, l| vec![(0, l, 2)],
        |_, l| vec![(0, l, 3)],
    ];
    for pattern in patterns {
        for b in &bends.blocks {
            blocks.push((b.clone(), crate::simulation::parcels::frontage::tests::sweeps_fixtures::zoning_by(b, pattern)));
        }
    }
    let (mut a, mut b, mut front) = (LotScratch::default(), LotScratch::default(), Vec::new());
    let (mut asks, mut early, mut lots) = (0, 0, 0);
    for (block, zoning) in &blocks {
        let (Some(cut), Ok(whole)) = (cut_block(block, zoning), Block::new(&block.input)) else {
            continue;
        };
        for (i, p) in cut.parcels[..cut.free as usize].iter().enumerate() {
            let Some(u) = cut.land_use[i] else {
                continue;
            };
            let profile = Cut::of(u).profile();
            let whole = cut.given_block(i).unwrap_or(&whole);
            frontage_flags(whole, &p.polygon, &mut front);
            for &need in &needs {
                asks += 1;
                let reach = need.0.max(profile.rect_width) + profile.rect_width;
                early += u64::from(lot_out_of_reach(&p.polygon, &front, reach));
                let with = landing_lot(whole, &p.polygon, &front, &profile, need, &mut a);
                let without = landing_lot_by_fit(whole, &p.polygon, &front, &profile, need, &mut b);
                assert_eq!(with, without, "parcel {i} need {need:?}");
                if with.is_ok() {
                    lots += 1;
                    assert_eq!((&a.lot, &a.rest), (&b.lot, &b.rest));
                }
            }
        }
    }
    assert!(early * 2 > asks, "the early test refuses most asks: {early} of {asks}");
    assert!(lots > 0, "{lots} lots of {asks} asks");
    eprintln!("RECORD the early test: {asks} asks, {early} refused early, {lots} lots");
}

/// P28-1 widened to every class (round UN3, `docs/parcels.md` 20.33 and the amendment of 9.1
/// step 5), on the strips' land of the town with bends zoned whole for houses and of the user's
/// town as zoned: on every free house parcel, for the smallest house, the two row houses and an
/// authored site's rectangle, a lot the lot function cuts and the kernel's trial keeps leaves its
/// rest a free parcel to the bit; with a building on the rest, the lot released alone is a free
/// parcel again (its land, to the lattice rounding of 1 mm along its outline, in one parcel), and
/// with the lot built the rest released alone the same; both released in either order give the
/// free cut back byte for byte. A corner parcel whose corner lies at the high end of its frame
/// takes its lot there unless that end is refused.
#[test]
fn every_class_on_a_lot_of_a_house_parcel_gives_it_back_in_any_order() {
    use crate::simulation::parcels::check::road_edge_flags;
    use crate::simulation::parcels::lot::corner_is_high;
    let sets = crate::nodes::sim::city_tests::parcels::frontage_sweeps_fixtures::game_blocks();
    let (_, bends) = (sets.iter())
        .find(|(name, _)| name.contains("bends"))
        .unwrap();
    let mut blocks: Vec<(RoadBlock, BlockZoning)> = (crate::simulation::parcels::frontage::tests::review_fixtures::town().into_iter())
        .map(|t| (t.block, t.zoning))
        .collect();
    for b in &bends.blocks {
        blocks.push((b.clone(), crate::simulation::parcels::frontage::tests::sweeps_fixtures::zoning_by(b, |_, l| vec![(0, l, 0)])));
    }
    let profile = Cut::of(LandUse::ResidentialLow).profile();
    let needs = [(17_700, 21_440), (35_400, 27_400), (40_800, 29_600), (20_000, 30_000)];
    let (mut s, mut front, mut road) = (LotScratch::default(), Vec::new(), Vec::new());
    // per need: lots kept, of them at a corner; trials refused
    let mut lots = [0u32; 4];
    // lots of parcels whose corner is at the high end: at the low end (the corner end refused),
    // at the corner
    let (mut corners, mut refused) = ([0u32; 2], 0);
    for (block, zoning) in &blocks {
        let (free0, keys0) = free_with(block, zoning, &[]);
        let Ok(whole) = Block::new(&block.input) else {
            continue;
        };
        let Some(cut) = cut_block(block, zoning) else {
            continue;
        };
        for (i, p) in free0.iter().enumerate() {
            if cut.land_use[i] != Some(LandUse::ResidentialLow) {
                continue;
            }
            let given = cut.given_block(i).unwrap_or(&whole);
            frontage_flags(given, &p.polygon, &mut front);
            for (k, &need) in needs.iter().enumerate() {
                let Ok(high) = landing_lot(given, &p.polygon, &front, &profile, need, &mut s) else {
                    continue;
                };
                let (lot, rest) = (s.lot.clone(), s.rest.clone());
                let (free1, _) = free_with(block, zoning, std::slice::from_ref(&lot));
                if !lot_cut_stands(&free0, i, &free1, &rest) {
                    refused += 1;
                    continue;
                }
                lots[k] += 1;
                // a corner parcel's lot holds the corner
                road_edge_flags(given, &p.polygon, &mut road);
                if let Some((found, _)) = crate::simulation::parcels::rect::rect_fit_room_longest(
                    &p.polygon,
                    &front,
                    need.0.max(profile.rect_width),
                    need.1.max(profile.rect_depth),
                    &mut Default::default(),
                ) && corner_is_high(&p.polygon, &front, &road, found.dir)
                {
                    // the corner end is tried first; its refusal leaves the lot at the other
                    corners[usize::from(high)] += 1;
                }
                let new1: Vec<&Parcel> = (free1.iter())
                    .filter(|q| !free0.iter().any(|f| f.polygon == q.polygon))
                    .collect();
                assert!(
                    new1.len() == 1 && rest_in_parcels(&rest, twice_area(&new1[0].polygon)),
                    "need {need:?}: the rest {rest:?} is one free parcel: {:?}",
                    new1.iter().map(|q| &q.polygon).collect::<Vec<_>>()
                );
                let both = [lot.clone(), rest.clone()];
                // each released alone, the other built: its land in one new free parcel
                for (gone, other) in [(0, 1), (1, 0)] {
                    let (alone, _) = free_with(block, zoning, std::slice::from_ref(&both[other]));
                    let new: Vec<&Parcel> = (alone.iter())
                        .filter(|q| !free0.iter().any(|f| f.polygon == q.polygon))
                        .collect();
                    assert_eq!(new.len(), 1, "need {need:?}: one parcel for the freed land");
                    assert!(
                        rest_in_parcels(&both[gone], twice_area(&new[0].polygon)),
                        "need {need:?}: the freed land is that parcel"
                    );
                }
                for order in [[0, 1], [1, 0]] {
                    let mut built = both.to_vec();
                    built.retain(|q| *q != both[order[0]]);
                    free_with(block, zoning, &built);
                    built.retain(|q| *q != both[order[1]]);
                    assert_eq!(free_with(block, zoning, &built), (free0.clone(), keys0.clone()));
                }
            }
        }
    }
    // the house, the two row houses, the authored site; corner lots; trials refused
    assert_eq!((lots, corners, refused), ([8, 0, 0, 1], [2, 5], 0));
}
