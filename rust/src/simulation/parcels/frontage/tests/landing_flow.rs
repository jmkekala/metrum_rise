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
use crate::simulation::parcels::check::frontage_flags;
use crate::simulation::parcels::geom::twice_area;
use crate::simulation::parcels::lot::{LotScratch, landing_lot, lot_cut_stands, rest_in_parcels};
use crate::simulation::parcels::types::{Block, Parcel, Point};
use super::landing_flow_fixtures::{KIOSK, free_with};

// The shop block and its widest shop parcel (114 m of street), the first of its cut.
const SHOP_BLOCK: u64 = 16_087_950_481_546_048_669;
const WIDE: usize = 0;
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
