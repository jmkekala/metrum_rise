// SPDX-License-Identifier: GPL-3.0-or-later

//! The lot function's cases (`docs/parcels.md` section 20.28, rules 2 to 4) on small hand-made
//! parcels: a lot at the low end, at the high end, and each reason a landing takes the whole
//! parcel. Each parcel is a block of its own whose first edges are its street.

use super::*;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::types::{BlockInput, EdgeKind, NO_SIDE, StreetSide};

// A kiosk's recipe rectangle (the pinned pack table of section 20.28).
const KIOSK: (i64, i64) = (15_000, 18_350);

// The parcel `outline` as a block whose first `streets` edges are one street side.
fn parcel(outline: &[[i64; 2]], streets: usize) -> (Block, Vec<bool>) {
    let n = outline.len();
    let input = BlockInput {
        corners: Vec::new(),
        key: 28,
        outline: outline.to_vec(),
        edge_kind: (0..n)
            .map(|i| {
                if i < streets {
                    EdgeKind::Street
                } else {
                    EdgeKind::Land
                }
            })
            .collect(),
        edge_side: (0..n)
            .map(|i| if i < streets { 0 } else { NO_SIDE })
            .collect(),
        sides: vec![StreetSide {
            start_key: 1,
            end_key: 2,
            dead_end: false,
            rim: None,
        }],
        built: Vec::new(),
    };
    let block = Block::new(&input).unwrap();
    let mut front = Vec::new();
    frontage_flags(&block, outline, &mut front);
    (block, front)
}

// The lot of a kiosk on `outline` under the shops' profile.
fn kiosk_lot(outline: &[[i64; 2]], streets: usize) -> (Result<bool, LotRefusal>, LotScratch) {
    let (block, front) = parcel(outline, streets);
    let profile = LandUse::CommercialLow.profile_in_force();
    let mut s = LotScratch::default();
    let got = landing_lot(&block, outline, &front, &profile, KIOSK, &mut s);
    (got, s)
}

#[test]
fn the_shops_profile_is_the_one_the_design_measured() {
    let profile = LandUse::CommercialLow.profile_in_force();
    assert_eq!((profile.rect_width, profile.rect_depth), (23_350, 32_500));
}

/// A 60 m parcel takes a kiosk's lot at its low end, as wide as the profile and 2 mm more, as
/// deep as the parcel; the rest is a parcel of its own, and lot and rest tile the parcel.
#[test]
fn a_wide_parcel_is_cut_at_its_low_end() {
    let outline = [[0, 0], [60_000, 0], [60_000, 40_000], [0, 40_000]];
    let (got, s) = kiosk_lot(&outline, 1);
    assert_eq!(got, Ok(false));
    assert_eq!(
        s.lot,
        vec![[0, 0], [23_352, 0], [23_352, 40_000], [0, 40_000]]
    );
    assert_eq!(s.lot_front, vec![true, false, false, false]);
    assert_eq!(
        s.rest,
        vec![[23_352, 0], [60_000, 0], [60_000, 40_000], [23_352, 40_000]]
    );
    assert_eq!(
        twice_area(&s.lot) + twice_area(&s.rest),
        twice_area(&outline)
    );
}

/// A parcel whose low end leaves a rest with too little frontage (its street shorter than its
/// back) is refused there, and at its high end the same: the whole parcel, the low end's reason.
#[test]
fn a_rest_with_too_little_street_is_no_parcel() {
    let outline = [[0, 0], [46_000, 0], [56_000, 40_000], [-10_000, 40_000]];
    let (got, _) = kiosk_lot(&outline, 1);
    assert_eq!(got, Err(LotRefusal::RestNoParcel));
}

/// A parcel of 40 m: the rest beyond a lot would be 16.6 m, under the profile's width.
#[test]
fn a_parcel_under_two_profiles_wide_has_no_room() {
    let outline = [[0, 0], [40_000, 0], [40_000, 40_000], [0, 40_000]];
    assert_eq!(kiosk_lot(&outline, 1).0, Err(LotRefusal::NoRoom));
    // and one the cut rectangle does not fit at all (shallower than the profile)
    let shallow = [[0, 0], [80_000, 0], [80_000, 30_000], [0, 30_000]];
    assert_eq!(kiosk_lot(&shallow, 1).0, Err(LotRefusal::NoRoom));
}

/// A bay entering from the parcel's side crosses both cut lines: each cuts three pieces.
#[test]
fn a_line_that_cuts_three_pieces_is_refused() {
    let outline = [
        [0, 0],
        [70_000, 0],
        [70_000, 36_000],
        [10_000, 36_000],
        [10_000, 40_000],
        [70_000, 40_000],
        [70_000, 50_000],
        [0, 50_000],
    ];
    assert_eq!(kiosk_lot(&outline, 1).0, Err(LotRefusal::NotTwoPieces));
}

/// A street of two edges bent by 24 degrees: the frame runs along its chord, 12 degrees off
/// each edge, so a line square to it meets a street edge more than 10 degrees off at both ends.
#[test]
fn a_line_across_a_bent_street_is_not_square() {
    let outline = [
        [0, 0],
        [40_000, 0],
        [80_000, 17_800],
        [80_000, 70_000],
        [0, 70_000],
    ];
    assert_eq!(kiosk_lot(&outline, 2).0, Err(LotRefusal::NotSquare));
}

/// A parcel whose low end is refused takes its lot at the high end: the bay crosses the low
/// line only.
#[test]
fn a_refused_low_end_gives_the_high_end() {
    let outline = [
        [0, 0],
        [80_000, 0],
        [80_000, 50_000],
        [0, 50_000],
        [0, 40_000],
        [40_000, 40_000],
        [40_000, 36_000],
        [0, 36_000],
    ];
    let (got, s) = kiosk_lot(&outline, 1);
    assert_eq!(got, Ok(true));
    assert_eq!(
        s.lot,
        vec![[56_648, 0], [80_000, 0], [80_000, 50_000], [56_648, 50_000]]
    );
    assert_eq!(
        twice_area(&s.lot) + twice_area(&s.rest),
        twice_area(&outline)
    );
}

/// The rest's land counts as held when the new parcels' area is the rest's within 9 mm along
/// its outline (the clip's 1 mm and the take-out's seam, `PARCEL-45`), and not when it is lost
/// or held in part.
#[test]
fn the_rest_is_held_within_the_seam_along_its_outline() {
    let rest = [[0, 0], [30_000, 0], [30_000, 40_000], [0, 40_000]];
    let area = twice_area(&rest);
    // the perimeter is 140 m, each of its four edges rounded up by 1 mm; 9 mm along it
    let slack = 2 * 140_004 * 9;
    assert!(rest_in_parcels(&rest, area));
    assert!(rest_in_parcels(&rest, area - slack));
    assert!(!rest_in_parcels(&rest, area - slack - 1));
    assert!(!rest_in_parcels(&rest, 0));
}

/// A group of 70 m under the apartments' profile, for a building 50 m wide: with a free parcel
/// after it the lot stands at the low end and the rest of 20 m is that parcel's, with one
/// before it the lot stands at the high end, with none there is no lot; at 85 m the rest is a
/// parcel of its own. Once its buffers have grown the function allocates nothing.
#[test]
fn a_groups_narrow_rest_goes_to_the_parcel_beside() {
    let profile = LandUse::ResidentialHigh.profile_in_force();
    let mut s = LotScratch::default();
    let mut lot = |width: i64, beside: [Option<u32>; 2]| {
        let outline = [[0, 0], [width, 0], [width, 40_000], [0, 40_000]];
        let (block, front) = parcel(&outline, 1);
        let ends = GroupEnds { side: 0, beside };
        let need = (50_000, 30_000);
        let got = group_lot(&block, &outline, &front, &profile, need, Some(&ends), &mut s);
        let got = got.map(|high| (high, s.beside, s.lot[0][0], twice_area(&s.lot) / 80_000));
        (got, s.buffer_marks())
    };
    // both ends and both kinds of rest once: the buffers have grown
    let _ = (lot(85_000, [None, None]), lot(70_000, [Some(4), None]));
    let grown = lot(70_000, [Some(4), Some(7)]).1;
    let mut lot = |width, beside| {
        let (got, marks) = lot(width, beside);
        assert_eq!(marks, grown, "nothing allocated");
        got
    };
    assert_eq!(lot(70_000, [Some(4), Some(7)]), Ok((false, Some(7), 0, 50_002)));
    assert_eq!(lot(70_000, [Some(4), None]), Ok((true, Some(4), 19_998, 50_002)));
    assert_eq!(lot(70_000, [None, None]), Err(LotRefusal::NoRoom));
    assert_eq!(lot(85_000, [Some(4), Some(7)]), Ok((false, None, 0, 50_002)));
    assert_eq!(lot(85_000, [None, None]), Ok((false, None, 0, 50_002)));
}

/// Once its buffers have grown, the function writes the same lot again from the same scratch:
/// a pure function of its arguments.
#[test]
fn the_lot_is_a_function_of_its_arguments() {
    let wide = [[0, 0], [60_000, 0], [60_000, 40_000], [0, 40_000]];
    let other = [[0, 0], [46_000, 0], [56_000, 40_000], [-10_000, 40_000]];
    let (block, front) = parcel(&wide, 1);
    let (other_block, other_front) = parcel(&other, 1);
    let profile = LandUse::CommercialLow.profile_in_force();
    let mut s = LotScratch::default();
    let first = landing_lot(&block, &wide, &front, &profile, KIOSK, &mut s);
    let (lot, rest) = (s.lot.clone(), s.rest.clone());
    let _ = landing_lot(&other_block, &other, &other_front, &profile, KIOSK, &mut s);
    assert_eq!(
        landing_lot(&block, &wide, &front, &profile, KIOSK, &mut s),
        first
    );
    assert_eq!((s.lot.clone(), s.rest.clone()), (lot, rest));
}
