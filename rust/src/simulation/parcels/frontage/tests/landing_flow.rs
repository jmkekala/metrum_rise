// SPDX-License-Identifier: GPL-3.0-or-later

//! A parcel cut at a landing on the user's town of 2026-12-09 (`PARCEL-28`, `docs/parcels.md`
//! section 20.28), by coordinates: the flow of the book on one block, with the game's own lot
//! function (`lot::landing_lot`) and trial (`lot::lot_cut_stands`), the block cut with its built
//! parcels in the order of building as the book cuts it (`book::free::with_built`). A kiosk on
//! the wide shop parcel of the town's north-east shop block cuts it at its low end, a second
//! kiosk cuts the rest at its high end, each released lot gives its land back, and every order
//! of release gives the free cut back byte for byte.

use super::review_fixtures::town_cut;
use super::*;
use crate::simulation::parcels::blocks::TAKE_OUT_SEAM_MM;
use crate::simulation::parcels::book::free_parcel_key;
use crate::simulation::parcels::check::frontage_flags;
use crate::simulation::parcels::geom::twice_area;
use crate::simulation::parcels::lot::{LotScratch, landing_lot, lot_cut_stands, rest_in_parcels};
use crate::simulation::parcels::types::{Block, BuiltParcel, Parcel, Point};

// The shop block and its widest shop parcel (114 m of street), the first of its cut.
const SHOP_BLOCK: u64 = 16_087_950_481_546_048_669;
const WIDE: usize = 0;
// A kiosk's recipe rectangle.
const KIOSK: (i64, i64) = (15_000, 18_350);

// The block's free parcels and keys with `built` built, in the order given.
fn free_with(
    block: &RoadBlock,
    zoning: &BlockZoning,
    built: &[Vec<Point>],
) -> (Vec<Parcel>, Vec<u64>) {
    let mut with = block.clone();
    with.input.built = (built.iter())
        .map(|p| BuiltParcel { polygon: p.clone() })
        .collect();
    let cut = cut_block(&with, zoning).expect("a zoned block");
    let free = cut.parcels[..cut.free as usize].to_vec();
    let keys = free
        .iter()
        .map(|p| free_parcel_key(block.input.key, &p.polygon))
        .collect();
    (free, keys)
}

// A kiosk's landing on `polygon`: the lot, the rest and the end, by the game's lot function.
fn land(whole: &Block, polygon: &[Point], s: &mut LotScratch) -> (Vec<Point>, Vec<Point>, bool) {
    let profile = LandUse::CommercialLow.profile_in_force();
    let mut front = Vec::new();
    frontage_flags(whole, polygon, &mut front);
    let high = landing_lot(whole, polygon, &front, &profile, KIOSK, s).expect("a lot");
    (s.lot.clone(), s.rest.clone(), high)
}

/// Bar P28-1 on the town: the cut, the second cut, the join and the free cut given back in
/// every order of release, each landing passing the kernel's trial.
#[test]
fn the_wide_shop_parcel_is_cut_twice_and_given_back_in_any_order() {
    let (t, _) = town_cut(SHOP_BLOCK);
    let (block, zoning) = (&t.block, &t.zoning);
    let whole = Block::new(&block.input).unwrap();
    let mut s = LotScratch::default();
    let (free0, keys0) = free_with(block, zoning, &[]);
    assert_eq!(zoning_of(&t, WIDE), Some(LandUse::CommercialLow));
    // the first kiosk: the low end, the lot as deep as the parcel
    let (lot1, rest1, high1) = land(&whole, &free0[WIDE].polygon, &mut s);
    assert!(!high1);
    assert_eq!(
        lot1,
        vec![
            [411_486, 187_996],
            [412_483, 164_665],
            [448_233, 166_192],
            [445_207, 197_136],
            [412_643, 189_521],
            [412_444, 189_460],
            [411_926, 189_123],
            [411_587, 188_606]
        ]
    );
    assert_eq!(
        rest1,
        vec![
            [412_483, 164_665],
            [414_923, 107_518],
            [453_602, 111_301],
            [448_233, 166_192]
        ]
    );
    let (free1, keys1) = free_with(block, zoning, std::slice::from_ref(&lot1));
    assert!(
        lot_cut_stands(&free0, WIDE, &free1, &rest1),
        "the first trial stands"
    );
    let at = (free1.iter().position(|p| p.polygon == rest1)).expect("the rest a parcel to the bit");
    // the second kiosk, on the rest: its high end
    let (lot2, rest2, high2) = land(&whole, &rest1, &mut s);
    assert!(high2);
    assert_eq!(
        lot2,
        vec![
            [413_851, 132_631],
            [414_923, 107_518],
            [453_602, 111_301],
            [451_359, 134_232]
        ]
    );
    let both = [lot1.clone(), lot2.clone()];
    let (free2, _) = free_with(block, zoning, &both);
    assert!(
        lot_cut_stands(&free1, at, &free2, &rest2),
        "the second trial stands"
    );
    // the second lot released joins its rest again: the free parcels after the first landing
    assert_eq!(
        free_with(block, zoning, std::slice::from_ref(&lot1)),
        (free1, keys1)
    );
    // the first released alone joins the rest between the lots: one new free parcel, the first
    // lot's land and the second rest's together, none lost
    assert_eq!(
        rest2,
        vec![
            [412_483, 164_665],
            [413_851, 132_631],
            [451_359, 134_232],
            [448_233, 166_192]
        ]
    );
    let (free_b, _) = free_with(block, zoning, std::slice::from_ref(&lot2));
    let new: Vec<&Parcel> = (free_b.iter())
        .filter(|p| !free2.iter().any(|q| q.polygon == p.polygon))
        .collect();
    assert_eq!(new.len(), 1, "one parcel");
    assert!(
        !free_b.iter().any(|p| p.polygon == rest2),
        "the rest between joined"
    );
    let joined = twice_area(&new[0].polygon) - twice_area(&rest2);
    assert!(rest_in_parcels(&lot1, joined), "the first lot's land in it");
    // every order of release ends at the free cut, byte for byte
    for order in [[0, 1], [1, 0]] {
        let mut built = both.to_vec();
        for which in order {
            built.retain(|p| *p != both[which]);
            free_with(block, zoning, &built);
        }
        assert_eq!(
            free_with(block, zoning, &built),
            (free0.clone(), keys0.clone())
        );
    }
}

// The land use of the free parcel at `at` in the town block's cut.
fn zoning_of(t: &crate::simulation::parcels::frontage::tests::review_fixtures::TownBlock, at: usize) -> Option<LandUse> {
    cut_block(&t.block, &t.zoning).and_then(|c| c.land_use[at])
}

/// The lot function's reasons on real land: a kiosk's first landing on every shop parcel of the
/// town with bends, zoned whole for shops. Its curved streets give the reasons no hand-made
/// parcel above needs: the lot no parcel (a lot whose street bends off the frame), alongside
/// the rest; the building off its lot occurs on no set measured.
#[test]
fn a_kiosk_on_every_shop_parcel_of_the_town_with_bends() {
    use crate::simulation::parcels::lot::LotRefusal;
    let sets = crate::simulation::parcels::frontage::tests::sweeps_fixtures::game_blocks();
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
    let sets = crate::simulation::parcels::frontage::tests::sweeps_fixtures::game_blocks();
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
    let sets = crate::simulation::parcels::frontage::tests::sweeps_fixtures::game_blocks();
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
    let sets = crate::simulation::parcels::frontage::tests::sweeps_fixtures::game_blocks();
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

/// `PARCEL-45`: a factory's lot in a block with two box-split cuts, shops on one street and
/// industry on the next (the worked examples' block, 160 x 100 m). The shops' cut, the first,
/// keeps the built lot whole as a shape of its claim; the industry's cut takes it out widened by
/// the take-out's seam, so the rest comes back 5 mm short along the cut line (twice 605,000 mm2
/// short, where 1 mm along its outline allowed twice 165,643). The trial stands within the seam,
/// every other free parcel is the bit it was, and the lot released gives the free cut back byte
/// for byte (rule P28-1's wording).
#[test]
fn a_factory_lot_beside_an_earlier_cut_stands_less_the_seam() {
    use super::sweeps_fixtures::zoning_by;
    let block = super::closed_at(&super::rounded_block(160_000, 100_000), [0, 0]);
    let zoning = zoning_by(&block, |s, l| match s {
        0 => vec![(0, l, 2)],
        1 => vec![(0, l, 3)],
        _ => vec![],
    });
    let whole = Block::new(&block.input).unwrap();
    let (free0, keys0) = free_with(&block, &zoning, &[]);
    let cut = cut_block(&block, &zoning).unwrap();
    const FACTORY: usize = 3;
    assert_eq!(cut.land_use[FACTORY], Some(LandUse::IndustrialLow));
    assert!(cut.land_use[..FACTORY].contains(&Some(LandUse::CommercialLow)));
    // the food factory's recipe rectangle (the pack table of section 20.28)
    let profile = LandUse::IndustrialLow.profile_in_force();
    let mut front = Vec::new();
    frontage_flags(&whole, &free0[FACTORY].polygon, &mut front);
    let mut s = LotScratch::default();
    let polygon = &free0[FACTORY].polygon;
    landing_lot(&whole, polygon, &front, &profile, (65_175, 52_250), &mut s).expect("a lot");
    let (lot, rest) = (s.lot.clone(), s.rest.clone());
    assert_eq!(
        rest,
        vec![
            [65_505, 5_000],
            [87_823, 5_000],
            [87_823, 65_500],
            [65_505, 65_500],
            [65_505, 63_766],
            [65_505, 36_261],
            [65_505, 5_005]
        ]
    );
    let (free1, _) = free_with(&block, &zoning, std::slice::from_ref(&lot));
    assert!(
        lot_cut_stands(&free0, FACTORY, &free1, &rest),
        "the trial stands within the seam"
    );
    // every other free parcel the bit it was
    let others = |free: &[Parcel], skip: Option<usize>| -> Vec<Vec<Point>> {
        let mut v: Vec<Vec<Point>> = (free.iter().enumerate())
            .filter(|&(j, _)| Some(j) != skip)
            .map(|(_, p)| p.polygon.clone())
            .collect();
        v.sort_unstable();
        v
    };
    let new: Vec<&Parcel> = (free1.iter())
        .filter(|p| !free0.iter().any(|q| q.polygon == p.polygon))
        .collect();
    assert_eq!(new.len(), 1, "the rest in one parcel");
    let at = (free1.iter())
        .position(|p| p.polygon == new[0].polygon)
        .unwrap();
    assert_eq!(others(&free0, Some(FACTORY)), others(&free1, Some(at)));
    // the rest less the seam: 5 mm short along the 60.5 m cut line, nothing else
    assert_eq!(
        new[0].polygon,
        vec![
            [65_505, 5_000],
            [87_818, 5_000],
            [87_818, 5_005],
            [87_818, 65_500],
            [65_505, 65_500],
            [65_505, 63_766],
            [65_505, 36_261],
            [65_505, 5_005]
        ]
    );
    assert_eq!(
        twice_area(&new[0].polygon) - twice_area(&rest),
        -2 * TAKE_OUT_SEAM_MM as i128 * 60_500
    );
    // the lot released: the free cut, byte for byte
    assert_eq!(free_with(&block, &zoning, &[]), (free0, keys0));
}
