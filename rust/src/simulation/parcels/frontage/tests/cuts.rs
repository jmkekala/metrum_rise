// SPDX-License-Identifier: GPL-3.0-or-later

//! The cut per stretch by coordinates (`docs/parcels.md` section 20.3, the worked examples, bar
//! F1-3), a block zoned whole against today's cut (bar F1-1, a sample), and only the marked
//! stretch (bar F1-4).

use super::*;

const HOUSES: LineValue = LineValue::Land(LandUse::ResidentialLow);
const SHOPS: LineValue = LineValue::Land(LandUse::CommercialLow);
const WEST: usize = 0;
const SOUTH: usize = 1;
const NORTH: usize = 2;
const EAST: usize = 3;

// Each parcel's box in metres to a tenth, `[x0, y0, x1, y1]`.
fn boxes(parcels: &[Parcel]) -> Vec<[f64; 4]> {
    (parcels.iter())
        .map(|p| {
            let b = crate::simulation::parcels::geom::bounds(&p.polygon);
            [b[0], b[1], b[2], b[3]].map(|v| (v as f64 / 100.0).round() / 10.0)
        })
        .collect()
}

fn of_cut(cut: &FrontageCut, which: LandUse) -> Vec<Parcel> {
    (0..cut.free as usize)
        .filter(|&i| cut.cut_of(i) == Some(Cut::of(which)))
        .map(|i| cut.parcels[i].clone())
        .collect()
}

fn example_block() -> (RoadBlock, Vec<i64>) {
    let block = rounded_block(160_000, 120_000);
    let lengths = side_lengths(&block);
    // sides in normal form, by their start vertices: west, south, north, east
    let first = |s: usize| block.outline()[block.sides()[s].first_edge as usize];
    assert_eq!(
        [first(WEST), first(SOUTH), first(NORTH), first(EAST)],
        [
            [5_000, 113_000],
            [7_000, 5_000],
            [153_000, 115_000],
            [155_000, 7_000]
        ]
    );
    assert_eq!(lengths, vec![106_000, 146_000, 146_000, 106_000]);
    (closed_at(&block, [0, 0]), lengths)
}

fn checked(block: &RoadBlock, z: &BlockZoning) -> FrontageCut {
    let mut t = Tally::default();
    let cut = cut_and_check(block, z, &mut t).expect("a cut");
    assert_eq!(t.faults(), 0, "{}", t.line());
    cut
}

// Example 2, the user's case: houses along the south street, shops along the east street, west
// and north unzoned. Houses first: six parcels along the south curb, 40 m deep, the corner ones
// with their curb returns; shops: the east band less the houses' claim, two parcels from
// y = 45 m, the north one with its curb return. Since round U5 the houses' corner parcel at the
// east street takes the strip along the east curb up to y = 45 m and follows the curb return (a
// run's corner, section 7.3 step 2); before, it stopped 2.4 m short of that curb.
#[test]
fn the_users_case_by_coordinates() {
    let (block, lengths) = example_block();
    let z = zoning(
        4,
        &[
            (SOUTH, 0, lengths[SOUTH], HOUSES),
            (EAST, 0, lengths[EAST], SHOPS),
        ],
    );
    let cut = checked(&block, &z);
    assert_eq!(
        boxes(&of_cut(&cut, LandUse::ResidentialLow)),
        vec![
            [5.0, 5.0, 32.5, 45.0],
            [32.5, 5.0, 57.7, 45.0],
            [57.7, 5.0, 81.9, 45.0],
            [81.9, 5.0, 106.1, 45.0],
            [106.1, 5.0, 133.6, 45.0],
            [133.6, 5.0, 155.0, 45.0],
        ]
    );
    assert_eq!(
        boxes(&of_cut(&cut, LandUse::CommercialLow)),
        vec![[94.5, 45.0, 155.0, 69.3], [94.5, 69.3, 155.0, 115.0]]
    );
    // the houses' east corner parcel reaches the east street's curb
    let houses = of_cut(&cut, LandUse::ResidentialLow);
    let east_end = houses[5]
        .polygon
        .iter()
        .filter(|p| p[1] > 7_000)
        .map(|p| p[0])
        .max();
    assert_eq!(east_end.map(|x| (x + 50) / 100), Some(1_550));
    let in_any = |p: Point| {
        (cut.parcels.iter()).any(|q| {
            crate::simulation::parcels::geom::point_in_polygon(&q.polygon, p)
                != crate::simulation::parcels::geom::Place::Outside
        })
    };
    assert!(in_any([154_000, 30_000]));
    assert!(in_any([154_000, 50_000]));
    // every parcel's land use is its stretch's
    assert_eq!(
        cut.land_use[..cut.free as usize],
        [
            [Some(LandUse::ResidentialLow); 6].as_slice(),
            &[Some(LandUse::CommercialLow); 2]
        ]
        .concat()
    );
}

// Example 1: part of one side. Houses from 30 to 100 m along the south side: three parcels from
// the curb to y = 45 m, square at both ends; shops from 30 to 100 m along the east side instead:
// two parcels to the reach, square at both ends.
#[test]
fn part_of_one_side_is_parcelled_square_at_its_ends() {
    let (block, _) = example_block();
    let cut = checked(&block, &zoning(4, &[(SOUTH, 30_000, 100_000, HOUSES)]));
    assert_eq!(
        boxes(&cut.parcels),
        vec![
            [37.0, 5.0, 61.4, 45.0],
            [61.4, 5.0, 80.8, 45.0],
            [80.8, 5.0, 107.0, 45.0]
        ]
    );
    let cut = checked(&block, &zoning(4, &[(EAST, 30_000, 100_000, SHOPS)]));
    assert_eq!(
        boxes(&cut.parcels),
        vec![[94.5, 37.0, 155.0, 61.3], [94.5, 61.3, 155.0, 107.0]]
    );
}

// Example 4: strips beside box split on one side. Houses on the first 73 m of the south side,
// shops on the rest: the line between them is the stretch's end, x = 80 m; the shops reach it
// above the houses' rear too.
#[test]
fn strips_beside_box_split_on_one_side() {
    let (block, lengths) = example_block();
    let z = zoning(
        4,
        &[
            (SOUTH, 0, 73_000, HOUSES),
            (SOUTH, 73_000, lengths[SOUTH], SHOPS),
        ],
    );
    let cut = checked(&block, &z);
    assert_eq!(
        boxes(&of_cut(&cut, LandUse::ResidentialLow)),
        vec![
            [5.0, 5.0, 32.5, 45.0],
            [32.5, 5.0, 58.6, 45.0],
            [58.6, 5.0, 80.0, 45.0]
        ]
    );
    assert_eq!(
        boxes(&of_cut(&cut, LandUse::CommercialLow)),
        vec![[80.0, 5.0, 106.0, 65.5], [106.0, 5.0, 155.0, 65.5]]
    );
}

// Example 7: two rows facing. Houses along the south and north streets alone: six parcels on
// each, both rows 40 m deep; the land between them is in no parcel.
#[test]
fn two_rows_facing() {
    let (block, lengths) = example_block();
    let z = zoning(
        4,
        &[
            (SOUTH, 0, lengths[SOUTH], HOUSES),
            (NORTH, 0, lengths[NORTH], HOUSES),
        ],
    );
    let cut = checked(&block, &z);
    let b = boxes(&cut.parcels);
    assert_eq!(b.len(), 12);
    assert!(b.iter().all(|b| b[3] <= 45.0 || b[1] >= 75.0), "{b:?}");
    let _ = WEST;
}

// Two land uses of one cut side by side are one run: the parcels are those of the side zoned
// with one of them, so a recolouring moves no parcel, and a strips plot joined across their
// meeting place is one plot of one cut (section 20.4, joined plots); each parcel takes the land
// use with the most zoned frontage along it, a tie to the lower id.
#[test]
fn two_land_uses_of_one_cut_are_one_run() {
    let (block, lengths) = example_block();
    let rows = LineValue::Land(LandUse::ResidentialMedium);
    let one = checked(&block, &zoning(4, &[(SOUTH, 0, lengths[SOUTH], HOUSES)]));
    let two = checked(
        &block,
        &zoning(
            4,
            &[
                (SOUTH, 0, 73_000, HOUSES),
                (SOUTH, 73_000, lengths[SOUTH], rows),
            ],
        ),
    );
    assert_eq!(one.parcels, two.parcels);
    assert_eq!(one.parts, two.parts);
    let uses: Vec<Option<LandUse>> = two.land_use[..two.free as usize].to_vec();
    let low = Some(LandUse::ResidentialLow);
    let medium = Some(LandUse::ResidentialMedium);
    // x 7 to 32.5, 32.5 to 57.7, 57.7 to 81.9 (66 m of it before 80 m), then medium
    assert_eq!(uses, vec![low, low, low, medium, medium, medium]);
    // the strips' joined plots read the run as one side: a plot joins the neighbours across
    // the meeting place at 80 m, one of each land use, in the one cut
    let sites = crate::simulation::parcels::strip_sites(
        &two.parts[0].block,
        &crate::simulation::parcels::types::Profile::HOUSES,
        &two.parcels[..6],
        30_000,
        18_000,
    );
    assert!(
        (sites.groups.iter()).any(|g| g.parcels[..g.count as usize].contains(&2)
            && g.parcels[..g.count as usize].contains(&3)),
        "{:?}",
        sites.groups.iter().map(|g| g.parcels).collect::<Vec<_>>()
    );
}
