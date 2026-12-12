// SPDX-License-Identifier: GPL-3.0-or-later

//! A parcel cut at a landing on the user's town of 2026-12-09 (`PARCEL-28`, `docs/parcels.md`
//! section 20.28), by coordinates: the flow of the book on one block, with the game's own lot
//! function (`lot::landing_lot`) and trial (`lot::lot_cut_stands`), the block cut with its built
//! parcels in the order of building as the book cuts it (`book::free::with_built`). A kiosk on
//! the wide shop parcel of the town's north-east shop block cuts it at its low end, a second
//! kiosk cuts the rest at its high end, each released lot gives its land back, and every order
//! of release gives the free cut back byte for byte.

use super::review::town_cut;
use super::*;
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
fn zoning_of(t: &super::review::TownBlock, at: usize) -> Option<LandUse> {
    cut_block(&t.block, &t.zoning).and_then(|c| c.land_use[at])
}

/// The lot function's reasons on real land: a kiosk's first landing on every shop parcel of the
/// town with bends, zoned whole for shops. Its curved streets give the reasons no hand-made
/// parcel above needs: the lot no parcel (a lot whose street bends off the frame), alongside
/// the rest; the building off its lot occurs on no set measured.
#[test]
fn a_kiosk_on_every_shop_parcel_of_the_town_with_bends() {
    use crate::simulation::parcels::lot::LotRefusal;
    let sets = super::sweeps::game_blocks();
    let (_, blocks) = (sets.iter())
        .find(|(name, _)| name.contains("bends"))
        .unwrap();
    let profile = LandUse::CommercialLow.profile_in_force();
    let (mut s, mut front) = (LotScratch::default(), Vec::new());
    let mut count = std::collections::BTreeMap::new();
    for b in &blocks.blocks {
        let zoning = super::sweeps::zoning_by(b, |_, l| vec![(0, l, 2)]);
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
    let sets = super::sweeps::game_blocks();
    let (_, blocks) = (sets.iter())
        .find(|(name, _)| name.contains("bends"))
        .unwrap();
    let profile = LandUse::CommercialLow.profile_in_force();
    let mut parcels = Vec::new();
    for b in &blocks.blocks {
        let zoning = super::sweeps::zoning_by(b, |_, l| vec![(0, l, 2)]);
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
