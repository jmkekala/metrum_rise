// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the house recipe (`docs/parcels.md` section 21.3) by coordinates: each case of the
//! design's table, every house of the Kuopio pack on a plain parcel (the inputs as the pack gives
//! them, [`PACK`], checked against the pack itself by the ignored price list), the drive on the
//! left as the mirror of the right, the layout made again from its saved byte, the border's
//! shared stretches in both build orders, and determinism.

use super::border::{BorderScratch, BorderStretch, Neighbour, border_stretches};
use super::layout::PlotSurface;
use super::*;
use crate::assets::asset::validation::SETBACK_MIN_RUN_M;
use crate::simulation::parcels::place::tests::{centred, check_site};
use crate::simulation::parcels::types::Point;
use crate::simulation::parking::validation::ProofClass;

/// Every point of a layout's site in asset-local millimetres: the surfaces' corners, the
/// Driveway, each place's corners, the door way and the stop ways.
pub(super) fn layout_points(layout: &PlotLayout) -> Vec<[i64; 2]> {
    frame_points(layout)
        .iter()
        .map(|&p| layout.local_mm(p))
        .collect()
}

// The same points in R's frame.
fn frame_points(layout: &PlotLayout) -> Vec<[i64; 2]> {
    let mut rects = Vec::new();
    layout.surfaces(&mut rects);
    let mut points = Vec::new();
    let corners = |r: [i64; 4]| [[r[0], r[1]], [r[2], r[1]], [r[2], r[3]], [r[0], r[3]]];
    for s in &rects {
        points.extend(corners(s.rect));
    }
    for k in 0..layout.places() {
        points.extend(corners(layout.place(k)));
        points.extend(layout.stop_way(k));
    }
    points.push(layout.driveway().0);
    points.extend(layout.door_way().into_iter().flatten());
    points
}

/// The Kuopio pack's houses (0.3.1, read on 2026-12-08): id, building box `[A0, B0]`, `[A1, B1]`,
/// the door and its face, in the need's frame from the asset's origin, millimetres. Every one
/// fronts `+Z` and has one household.
// id, box low corner, box high corner, door, face
type PackRow = (&'static str, [i64; 2], [i64; 2], [i64; 2], DoorFace);

pub(super) const PACK: [PackRow; 20] = {
    use DoorFace::{Front as F, Left as L, Right as R};
    [
        ("house_1", [-6445, -2080], [4256, 12000], [-2350, -250], F),
        (
            "house_1_left",
            [-5330, -4001],
            [8750, 6701],
            [-3500, 2605],
            L,
        ),
        (
            "house_1_left_level_2",
            [-5330, -4001],
            [8750, 6701],
            [-3593, 2649],
            L,
        ),
        (
            "house_1_level_2",
            [-5961, -2858],
            [4740, 11223],
            [-1910, -1120],
            F,
        ),
        ("house_1_right", [-8750, -4001], [5330, 6701], [3500, 95], R),
        (
            "house_1_right_level_2",
            [-8750, -4001],
            [5330, 6701],
            [3593, 51],
            R,
        ),
        ("house_2", [-4869, -2980], [4212, 12000], [-240, 260], F),
        (
            "house_2_level_2",
            [-4922, -2980],
            [4159, 12001],
            [-290, 260],
            F,
        ),
        ("house_3", [-5387, -1681], [5314, 12000], [-1140, 420], F),
        (
            "house_3_left",
            [-4931, -4001],
            [8750, 6701],
            [-2830, 2454],
            L,
        ),
        (
            "house_3_left_level_2",
            [-4931, -4001],
            [8750, 6701],
            [-3188, 2552],
            L,
        ),
        (
            "house_3_level_2",
            [-5478, -2343],
            [5223, 11338],
            [-1330, -600],
            F,
        ),
        (
            "house_3_right",
            [-8750, -4001],
            [4931, 6701],
            [2830, 246],
            R,
        ),
        (
            "house_3_right_level_2",
            [-8750, -4001],
            [4931, 6701],
            [3188, 148],
            R,
        ),
        ("house_4", [-5610, 560], [5091, 13000], [-2860, 2060], R),
        (
            "house_4_left",
            [-1951, -4000],
            [8750, 8441],
            [6001, 6940],
            L,
        ),
        (
            "house_4_left_level_2",
            [-1951, -4000],
            [8750, 8441],
            [5999, 6943],
            L,
        ),
        (
            "house_4_level_2",
            [-5121, -147],
            [5579, 12294],
            [-2370, 1350],
            R,
        ),
        (
            "house_4_right",
            [-8750, -4000],
            [1950, 8440],
            [-6001, -2500],
            R,
        ),
        (
            "house_4_right_level_2",
            [-8750, -4000],
            [1950, 8440],
            [-5999, -2503],
            R,
        ),
    ]
};

fn pack_house(i: usize) -> HouseInputs {
    let (_, lo, hi, door, face) = PACK[i];
    HouseInputs::of([0, 1], lo, hi, door, face, 1)
}

pub(super) fn house(name: &str) -> HouseInputs {
    pack_house(PACK.iter().position(|row| row.0 == name).expect("a house"))
}

/// The pack's houses as read from the pack equal [`PACK`].
pub(super) fn assert_pack_table(houses: &[super::price::PackHouse]) {
    assert_eq!(houses.len(), PACK.len());
    for (h, row) in houses.iter().zip(PACK) {
        assert!(h.id.ends_with(&format!(".{}", row.0)), "{} {}", h.id, row.0);
        let i = &h.inputs;
        assert_eq!(
            (i.front, i.box_lo, i.box_hi, i.door, i.face, i.places),
            ([0, 1], row.1, row.2, row.3, row.4, 1),
            "{}",
            h.id
        );
    }
}

fn rectangle(w: i64, d: i64) -> Vec<Point> {
    vec![[0, 0], [w, 0], [w, d], [0, d]]
}

fn street_first(n: usize) -> Vec<bool> {
    let mut front = vec![false; n];
    front[0] = true;
    front
}

const KEY: u64 = 0x5EED;

// The block as its maker wrote it, for the street's line (round P13s): its outline, edge kinds,
// side labels and sides' keys from the normalised block (counter-clockwise, so the start keys
// are the normalised ones).
pub(super) fn streets_of(block: &crate::simulation::parcels::types::Block) -> BlockInput {
    use crate::simulation::parcels::types::StreetSide;
    BlockInput {
        corners: Vec::new(),
        key: block.key(),
        outline: block.outline().to_vec(),
        edge_kind: block.edge_kinds().to_vec(),
        edge_side: block.edge_sides().to_vec(),
        sides: (block.sides().iter())
            .map(|s| StreetSide {
                start_key: s.start_key,
                end_key: s.end_key,
                dead_end: s.dead_end,
                rim: s.rim,
            })
            .collect(),
        built: Vec::new(),
    }
}

// A plot by coordinates, on no block: no street side is found, so its street's line is the
// least gap (6 m) and every case below stands at it.
fn on(polygon: &[Point], front: &[bool], house: &HouseInputs) -> Result<PlotOnLand, Refusal> {
    let plot = Plot {
        origin: [1_000_000, 2_000_000],
        polygon,
        front,
    };
    let streets = BlockInput::default();
    plot_on(&plot, &streets, KEY, 3, house, &mut RectScratch::default())
}

// Places `house` and checks everything that needs no allocator: `R` and every point of the site
// inside the plot (`check_site`); every point inside `R`; the places, the drive and its Driveway
// clear of the building box; the pad's paving 2 m inside `R`; the setback surfaces on the street
// line and at least `SETBACK_MIN_RUN_M` long; the places and the Driveway at least the car
// class's sizes.
fn placed(polygon: &[Point], front: &[bool], house: &HouseInputs) -> PlotOnLand {
    let land = on(polygon, front, house).expect("the house takes the plot");
    let plot = Plot {
        origin: [1_000_000, 2_000_000],
        polygon,
        front,
    };
    let layout = &land.layout;
    let need = layout.need();
    if let Err(why) = check_site(&plot, &need, &land.placed, &layout_points(layout)) {
        panic!("{why}");
    }
    for p in frame_points(layout) {
        assert!(
            (0..=need.width).contains(&p[0]) && (0..=need.depth).contains(&p[1]),
            "{p:?} outside R"
        );
    }
    let k = layout.building();
    let overlap = |r: [i64; 4]| r[0] < k[2] && k[0] < r[2] && r[1] < k[3] && k[1] < r[3];
    let mut rects: Vec<PlotSurface> = Vec::new();
    layout.surfaces(&mut rects);
    let car = ProofClass::Car.proof();
    for k in 0..layout.places() {
        let r = layout.place(k);
        assert!(!overlap(r), "place {k} on the building");
        assert!((r[2] - r[0]) as f32 >= car.min_bay[0] * 1000.0);
        assert!((r[3] - r[1]) as f32 >= car.min_bay[1] * 1000.0);
    }
    let (drive, width) = layout.driveway();
    assert_eq!(drive[1], 0);
    assert!(width as f32 >= car.min_gate * 1000.0);
    for s in &rects {
        if s.name.starts_with("drive") {
            assert!(!overlap(s.rect), "{} on the building", s.name);
        }
        if s.setback {
            assert_eq!(s.rect[1], 0, "{} off the street line", s.name);
            assert!((s.rect[3] - s.rect[1]) as f32 >= SETBACK_MIN_RUN_M * 1000.0);
        } else {
            let inside = s.rect[0] >= BAND_CLEARANCE_MM.min(SIDE_GAP_MM)
                && s.rect[2] <= need.width - BAND_CLEARANCE_MM.min(SIDE_GAP_MM)
                && s.rect[1] >= 2_000
                && s.rect[3] <= need.depth - 2_000;
            assert!(inside, "{} {:?} within 2 m of R's side", s.name, s.rect);
        }
    }
    land
}

#[test]
fn every_house_of_the_pack_takes_a_plain_parcel() {
    let (polygon, front) = (rectangle(25_000, 40_000), street_first(4));
    for (i, row) in PACK.iter().enumerate() {
        let house = pack_house(i);
        let land = placed(&polygon, &front, &house);
        let layout = land.layout;
        let (w, d) = house.recipe_size();
        let bw = row.2[0] - row.1[0];
        assert_eq!(w, 2_000 + bw + 3_000 + 2_000, "{}", row.0);
        assert_eq!(d, 6_000 + row.2[1] - row.1[1] + 3_000, "{}", row.0);
        // rule (i): a side door puts the drive on its side
        match row.4 {
            DoorFace::Right => assert_eq!(layout.side(), DriveSide::Right, "{}", row.0),
            DoorFace::Left => assert_eq!(layout.side(), DriveSide::Left, "{}", row.0),
            DoorFace::Front => {
                let bit = mix(KEY ^ mix(3 ^ mix(DRIVE_SALT))) & 1;
                let side = [DriveSide::Right, DriveSide::Left][bit as usize];
                assert_eq!(layout.side(), side, "{}", row.0);
            }
        }
        // the building box at its gap from its side, its front face F back
        let k = layout.building();
        let a0 = match layout.side() {
            DriveSide::Right => SIDE_GAP_MM,
            DriveSide::Left => BAND_CLEARANCE_MM + 3_000,
        };
        assert_eq!(k, [a0, FRONT_GAP_MM, a0 + bw, FRONT_GAP_MM + d - 9_000]);
        // the door where the asset has it
        let need = layout.need();
        assert_eq!(
            layout.door(),
            [need.origin[0] + row.3[0], need.origin[1] + row.3[1]]
        );
        // R centred on the 25 m street: the start halfway along the room, in frame units
        let rect = land.placed.rect;
        assert_eq!(rect.dir, [25_000, 0]);
        assert_eq!(rect.along, i128::from((25_000 - w) * 25_000 / 2));
        // a side door's walk ends on the band; its way runs down the band's middle
        if row.4 != DoorFace::Front {
            let foot = layout.foot();
            let band = layout.band();
            assert!(foot[0] == band[0] || foot[0] == band[2], "{}", row.0);
            let way = layout.door_way().expect("a side door's way");
            assert_eq!(way[3], [(band[0] + band[2]) / 2, 0]);
        } else {
            assert!(layout.door_way().is_none());
        }
    }
}

#[test]
fn house_4s_walk_runs_through_its_notch_and_a_door_facing_its_walls_is_refused() {
    // house_4's wall ring (asset-local millimetres): the part at (-0.2592, -6.78), its
    // footprint an L with the notch at the front right, the door on the notch's inner wall
    let ring: Vec<[i64; 2]> = vec![
        [4741, -11260],
        [4741, -3260],
        [-2859, -3260],
        [-2859, -860],
        [-5259, -860],
        [-5259, -11260],
    ];
    let h4 = house("house_4");
    assert!(!h4.walk_crosses(std::slice::from_ref(&ring)));
    // the porch strip from the door to the box's right face, through the notch
    let land = placed(&rectangle(25_000, 40_000), &street_first(4), &h4);
    let layout = land.layout;
    let mut rects = Vec::new();
    layout.surfaces(&mut rects);
    let porch = rects.iter().find(|s| s.name == "porch").expect("a porch");
    let [ad, bd] = layout.door();
    assert_eq!(porch.rect, [ad, bd - 600, layout.building()[2], bd + 600]);
    // the band's paving reaches past the porch: max(F + 5,000, f + 600)
    let pad = rects.iter().find(|s| s.name == "drive pad").expect("a pad");
    assert_eq!(pad.rect[3], FRONT_GAP_MM + 5_000);
    // the same door facing left would walk through the house
    let into = HouseInputs::of([0, 1], h4.box_lo, h4.box_hi, h4.door, DoorFace::Left, 1);
    assert!(into.walk_crosses(&[ring]));
    // house_3's door stands 360 mm inside its porch ring, within the recess
    let footprint3: [[f64; 2]; 8] = [
        [5.0, -5.1],
        [5.0, 2.9],
        [0.3, 2.9],
        [0.3, 5.1],
        [-2.7, 5.1],
        [-2.7, 2.9],
        [-5.0, 2.9],
        [-5.0, -5.1],
    ];
    let ring3: Vec<[i64; 2]> = (footprint3.iter())
        .map(|p| {
            [
                ((p[0] - 0.0363) * 1000.0).round() as i64,
                ((p[1] - 5.16) * 1000.0).round() as i64,
            ]
        })
        .collect();
    assert!(!house("house_3").walk_crosses(&[ring3]));
}

#[test]
fn the_drive_on_the_left_is_the_mirror_and_the_building_is_placed() {
    for i in 0..PACK.len() {
        let house = pack_house(i);
        let (r, l) = (
            PlotLayout::make(&house, PlotForm::of_side(DriveSide::Right)),
            PlotLayout::make(&house, PlotForm::of_side(DriveSide::Left)),
        );
        assert_eq!(l.band(), r.mirrored(r.band()));
        assert_eq!(l.building(), r.mirrored(r.building()));
        for k in 0..r.places() {
            assert_eq!(l.place(k), r.mirrored(r.place(k)));
        }
        let (dr, dl) = (r.driveway(), l.driveway());
        assert_eq!((dl.0[0], dl.1), (r.need().width - dr.0[0], dr.1));
        // the model is not mirrored: the door keeps its place in the building
        assert_eq!(l.door()[0] - l.building()[0], r.door()[0] - r.building()[0]);
        assert_eq!(l.door()[1], r.door()[1]);
        assert_eq!(
            l.need().origin[0] - l.building()[0],
            r.need().origin[0] - r.building()[0]
        );
    }
}

#[test]
fn the_layout_is_made_again_from_its_saved_byte_to_the_bit() {
    for i in 0..PACK.len() {
        let house = pack_house(i);
        for form in (0..PlotForm::COUNT).map(PlotForm::of_index) {
            let layout = PlotLayout::make(&house, form);
            assert_eq!(PlotLayout::from_saved(layout.saved(), &house), Ok(layout));
        }
    }
    assert_eq!(
        PlotLayout::from_saved(16, &pack_house(0)),
        Err(Refusal::BadSaved)
    );
    assert_eq!(std::mem::size_of::<PlotLayout>(), 48);
    // on a plot: R from the saved site, the layout from its byte, the pose again
    let (polygon, front) = (rectangle(30_000, 40_000), street_first(4));
    let land = placed(&polygon, &front, &house("house_1"));
    let need = land.layout.need();
    assert_eq!(land.placed.saved.rect(&need), land.placed.rect);
    assert_eq!(land.placed.saved.pose(&need), land.placed.pose);
}

// The cases of 21.3's table, with house_1 (box 10.701 by 14.080, R 17.701 by 23.080).
#[test]
fn a_plain_parcel_has_its_house_centred() {
    let h1 = house("house_1");
    assert_eq!(h1.recipe_size(), (17_701, 23_080));
    let land = placed(&rectangle(23_000, 40_000), &street_first(4), &h1);
    // 5.299 m of room, 2.6495 m of lawn at each side: the start at 2,649.5 mm, whole in frame
    // units of 1 / 23,000 mm
    assert_eq!(land.placed.rect.along, 26_495 * 23_000 / 10);
    assert_eq!(land.placed.rect.across, 0);
    // a 23 m parcel 40 m deep: 16.92 m of rear lawn behind R
    assert_eq!(40_000 - 23_080, 16_920);
}

#[test]
fn just_large_enough_and_one_millimetre_less() {
    let h1 = house("house_1");
    let (w, d) = h1.recipe_size();
    let land = placed(&rectangle(w, d), &street_first(4), &h1);
    assert_eq!(land.placed.rect.along, 0);
    let k = land.layout.building();
    let band = land.layout.band();
    // the walls S from one side line, the band C from the other
    match land.layout.side() {
        DriveSide::Right => assert_eq!((k[0], w - band[2]), (SIDE_GAP_MM, BAND_CLEARANCE_MM)),
        DriveSide::Left => assert_eq!((band[0], w - k[2]), (BAND_CLEARANCE_MM, SIDE_GAP_MM)),
    }
    assert_eq!(
        on(&rectangle(w - 1, d), &street_first(4), &h1),
        Err(Refusal::NoFit)
    );
    assert_eq!(
        on(&rectangle(w, d - 1), &street_first(4), &h1),
        Err(Refusal::NoFit)
    );
}

#[test]
fn a_much_larger_parcel_takes_r_centred_in_its_room() {
    let h1 = house("house_1");
    let land = placed(&rectangle(60_000, 80_000), &street_first(4), &h1);
    assert_eq!(land.placed.rect.along, (60_000 - 17_701) * 60_000 / 2);
}

#[test]
fn a_corner_puts_the_drive_away_from_the_junction() {
    // a corner parcel: the side street along x = 0 (edge 4), the curb return (edge 0) and the
    // front street along y = 0 (edge 1), all frontage; R is found first along the side street
    // (the run starts at edge 4), the junction at its high-t end, its left seen from that street
    let polygon: Vec<Point> = vec![
        [0, 6_000],
        [6_000, 0],
        [30_000, 0],
        [30_000, 40_000],
        [0, 40_000],
    ];
    let front = vec![true, true, false, false, true];
    let h1 = house("house_1");
    let land = placed(&polygon, &front, &h1);
    assert_eq!(land.placed.rect.dir, [0, -34_000]);
    assert_eq!(land.layout.side(), DriveSide::Right);
    // the mirror parcel: its run starts at the front street, so R stands along that street and
    // the junction is again at R's high-t end: the drive again on the right, away from it
    let mirror: Vec<Point> = polygon.iter().rev().map(|p| [p[0], -p[1]]).collect();
    // reversed outline: edge i of the mirror is edge (n - 2 - i) mod n of the original
    let n = polygon.len();
    let mfront: Vec<bool> = (0..n).map(|i| front[(2 * n - 2 - i) % n]).collect();
    let land = placed(&mirror, &mfront, &h1);
    assert_eq!(land.placed.rect.dir, [-24_000, 0]);
    assert_eq!(land.layout.side(), DriveSide::Right);
    // a side door outranks the corner
    let land = placed(&polygon, &front, &house("house_1_left"));
    assert_eq!(land.layout.side(), DriveSide::Left);
}

#[test]
fn rule_ii_reads_which_end_of_r_the_turning_frontage_lies_at() {
    // a 40 m square, the street along y = 0 (edge 0); R 18 m wide at x in [12, 30] m
    let square = rectangle(40_000, 40_000);
    let rect = FoundRect {
        anchor: [0, 0],
        dir: [40_000, 0],
        along: 12_000 * 40_000,
        across: 0,
        width: 18_000 * 40_000,
        depth: 20_000 * 40_000,
    };
    let side = |front: &[bool]| {
        let plot = Plot {
            origin: [0, 0],
            polygon: &square,
            front,
        };
        drive_side(DoorFace::Front, &plot, &rect, KEY, 3)
    };
    let hash =
        [DriveSide::Right, DriveSide::Left][(mix(KEY ^ mix(3 ^ mix(DRIVE_SALT))) & 1) as usize];
    assert_eq!(side(&[true, false, false, false]), hash);
    // the side street on the left side line (edge 3, x = 0): wholly at t <= along, the junction
    // at R's low-t end, its right seen from the street: the drive goes left
    assert_eq!(side(&[true, false, false, true]), DriveSide::Left);
    // on the right side line (edge 1, x = 40 m): the mirror case
    assert_eq!(side(&[true, true, false, false]), DriveSide::Right);
    // both: undecided, the hash
    assert_eq!(side(&[true, true, false, true]), hash);
    // the back street (edge 2) runs against R's frame but spans it: it decides nothing
    assert_eq!(side(&[true, false, true, false]), hash);
}

#[test]
fn a_dead_end_parcel_is_served_at_its_cap_or_not_at_all() {
    // a fan at a dead end: a cap of 22 m, widening behind
    let fan: Vec<Point> = vec![[0, 0], [22_000, 0], [40_000, 40_000], [-18_000, 40_000]];
    assert!(on(&fan, &street_first(4), &house("house_1")).is_ok());
    placed(&fan, &street_first(4), &house("house_1"));
    // a cap of 12 m: R (17.7 m) does not stand on it, however much land lies behind
    let narrow: Vec<Point> = vec![[0, 0], [12_000, 0], [40_000, 40_000], [-28_000, 40_000]];
    assert_eq!(
        on(&narrow, &street_first(4), &house("house_1")),
        Err(Refusal::NoFit)
    );
}

#[test]
fn a_curved_frontage_takes_r_on_its_chord() {
    let polygon: Vec<Point> = vec![
        [0, 0],
        [10_000, -800],
        [20_000, -1_100],
        [30_000, -800],
        [40_000, 0],
        [40_000, 40_000],
        [0, 40_000],
    ];
    let mut front = vec![false; polygon.len()];
    front[..4].fill(true);
    let land = placed(&polygon, &front, &house("house_1"));
    assert_eq!(land.placed.rect.dir, [40_000, 0]);
    // the lowest height where 17.7 m of street line lies in the land: the vertices at -0.8 m
    assert_eq!(land.placed.rect.across, -800 * 40_000);
}

#[test]
fn a_joined_plot_holds_a_turned_house_no_single_parcel_holds() {
    let turned = house("house_1_left");
    assert_eq!(turned.recipe_size().0, 21_080);
    assert_eq!(
        on(&rectangle(11_000, 40_000), &street_first(4), &turned),
        Err(Refusal::NoFit)
    );
    // two such parcels joined (section 10): one polygon, the same steps
    let joined: Vec<Point> = vec![
        [0, 0],
        [11_000, 0],
        [22_000, 0],
        [22_000, 40_000],
        [11_000, 40_000],
        [0, 40_000],
    ];
    let mut front = vec![false; joined.len()];
    front[..2].fill(true);
    placed(&joined, &front, &turned);
}

#[test]
fn the_same_inputs_give_the_same_bytes() {
    let polygon = rectangle(26_000, 41_000);
    let front = street_first(4);
    for i in 0..PACK.len() {
        let (a, b) = (
            on(&polygon, &front, &pack_house(i)),
            on(&polygon, &front, &pack_house(i)),
        );
        assert_eq!(a, b);
        let (sa, sb) = (
            a.unwrap().layout.to_site(&pack_house(i)),
            b.unwrap().layout.to_site(&pack_house(i)),
        );
        assert_eq!(format!("{sa:?}"), format!("{sb:?}"));
    }
}

#[test]
fn to_site_gives_the_layout_in_the_manifests_types_inside_its_lot() {
    use crate::assets::AnchorType;
    for (i, row) in PACK.iter().enumerate() {
        let house = pack_house(i);
        for form in (0..PlotForm::COUNT).map(PlotForm::of_index) {
            let layout = PlotLayout::make(&house, form);
            let site = layout.to_site(&house);
            let [lo, hi] = site.lot;
            let need = layout.need();
            assert_eq!(
                ((hi[0] - lo[0]) * 1000.0).round() as i64,
                need.width,
                "{}",
                row.0
            );
            let inside = |p: [f32; 2]| {
                p[0] >= lo[0] - 1e-3
                    && p[0] <= hi[0] + 1e-3
                    && p[1] >= lo[1] - 1e-3
                    && p[1] <= hi[1] + 1e-3
            };
            let types: Vec<AnchorType> = site.anchors.iter().map(|a| a.anchor_type).collect();
            assert_eq!(
                types,
                [
                    AnchorType::Entrance,
                    AnchorType::Driveway,
                    AnchorType::Parking
                ]
            );
            for a in &site.anchors[1..] {
                assert!(inside([a.position[0], a.position[2]]));
                // pointing in: against the +Z frontage
                assert_eq!(a.forward, [-0.0, 0.0, -1.0]);
            }
            // one material (round P13q): every piece is laid in the sidewalk's asphalt, a
            // walked piece keeping its flush row and a driven one its kerb
            use crate::assets::{SiteSurfaceEdge, SiteSurfaceMaterial};
            for s in &site.surfaces {
                assert!(s.vertices.iter().all(|&p| inside(p)));
                assert_eq!(s.material, SiteSurfaceMaterial::Asphalt, "{} {}", row.0, s.name);
                let walked = matches!(s.name.as_str(), "porch" | "walk" | "path");
                let edge = if walked { SiteSurfaceEdge::Flush } else { SiteSurfaceEdge::Kerb };
                assert_eq!(s.edge_kind(), edge, "{} {}", row.0, s.name);
            }
            for way in site
                .door_way
                .iter()
                .chain(site.stop_ways.iter().map(|(_, w)| w))
            {
                assert!(way.iter().all(|&p| inside(p)));
            }
            assert_eq!(site.stop_ways.len(), 1);
            assert_eq!(site.stop_ways[0].0, 2);
            // the stop way ends at the door: the main entrance's own position (round P13c),
            // which the layout reads to the millimetre
            let end = *site.stop_ways[0].1.last().unwrap();
            assert_eq!(end, [house.entrance.position[0], house.entrance.position[2]]);
            let door = layout.local_m(layout.door());
            assert!((0..2).all(|c| (end[c] - door[c]).abs() <= 0.0005), "{end:?} {door:?}");
        }
    }
}

// The border of two neighbours that share a side line: exactly one stretch on the shared line,
// whichever is built first; the street rows 750 mm in.
#[test]
fn a_shared_side_line_is_hedged_once_in_either_build_order() {
    let p: Vec<Point> = rectangle(20_000, 30_000);
    let q: Vec<Point> = vec![[20_000, 0], [40_000, 0], [40_000, 40_000], [20_000, 40_000]];
    let front = street_first(4);
    let mut scratch = BorderScratch::default();
    let rows = |poly: &[Point], id: u64, nbs: &[Neighbour<'_>], scratch: &mut BorderScratch| {
        let mut out = Vec::new();
        border_stretches(poly, &front, id, nbs, scratch, &mut out);
        out
    };
    let on_shared = |r: &BorderStretch| r.from[0] == 20_000 && r.to[0] == 20_000;
    let shared = |a: &[BorderStretch], b: &[BorderStretch]| {
        a.iter()
            .chain(b)
            .filter(|r| on_shared(r))
            .copied()
            .collect::<Vec<_>>()
    };
    // P first (id 1), then Q (id 2) with P beside it
    let p1 = rows(&p, 1, &[], &mut scratch);
    let q2 = rows(&q, 2, &[Neighbour { id: 1, polygon: &p, fenced: false }], &mut scratch);
    let first = shared(&p1, &q2);
    // Q first (id 1), then P (id 2) with Q beside it
    let q1 = rows(&q, 1, &[], &mut scratch);
    let p2 = rows(&p, 2, &[Neighbour { id: 1, polygon: &q, fenced: false }], &mut scratch);
    let second = shared(&q1, &p2);
    // the 30 m both have: once; Q's last 10 m: Q's own, joined at its corner only
    let covered =
        |rows: &[BorderStretch]| -> i64 { rows.iter().map(|r| (r.to[1] - r.from[1]).abs()).sum() };
    assert_eq!(covered(&first), 40_000);
    assert_eq!(covered(&second), 40_000);
    assert!(q2.iter().any(|r| on_shared(r)
        && r.from == [20_000, 40_000]
        && r.to == [20_000, 30_000]
        && r.join_from
        && !r.join_to));
    // a neighbour of higher id takes nothing away
    assert_eq!(
        rows(&p, 1, &[Neighbour { id: 2, polygon: &q, fenced: false }], &mut scratch),
        p1
    );
    // the street row: edge 0 moved 750 mm in, from the smallest vertex
    assert_eq!(
        p1[0],
        BorderStretch {
            from: [0, 750],
            to: [20_000, 750],
            join_from: true,
            join_to: true,
            street: true
        }
    );
    assert_eq!(p1.len(), 4);
}

#[test]
fn a_street_row_on_a_slanted_edge_is_moved_in_by_the_rounded_normal() {
    // a 3-4-5 edge: the inset 750 along the left normal (-0.8, 0.6) is (-600, 450) exactly
    let polygon: Vec<Point> = vec![[0, 0], [30_000, 40_000], [0, 40_000]];
    let mut out = Vec::new();
    border_stretches(
        &polygon,
        &[true, false, false],
        1,
        &[],
        &mut BorderScratch::default(),
        &mut out,
    );
    assert_eq!((out[0].from, out[0].to), ([-600, 450], [29_400, 40_450]));
}

// A block of one street side along the plot polygon's frontage edges, its start key `key`: the
// street's line of round P13s by coordinates.
fn one_side(polygon: &[Point], front: &[bool], key: u64) -> BlockInput {
    use crate::simulation::parcels::types::{EdgeKind, NO_SIDE, StreetSide};
    BlockInput {
        corners: Vec::new(),
        key: 1,
        outline: polygon.to_vec(),
        edge_kind: (front.iter())
            .map(|&f| if f { EdgeKind::Street } else { EdgeKind::Land })
            .collect(),
        edge_side: front.iter().map(|&f| if f { 0 } else { NO_SIDE }).collect(),
        sides: vec![StreetSide {
            start_key: key,
            end_key: !key,
            dead_end: false,
            rim: None,
        }],
        built: Vec::new(),
    }
}

// The first side key whose street's line is `step`, counting from `from`.
fn key_with_line(step: u8, from: u64) -> u64 {
    (from..).find(|&k| line_of_key(k) == step).expect("a key")
}

/// Bar P13s-1 by coordinates: the street's line is the side key's pick (each of 6, 8 and 10 m
/// for some key, at their weights' shares over many keys); every house on the side stands at
/// it, whatever its parcel's width; a shallow parcel takes the steps its depth's room holds,
/// never under 6 m; a corner plot takes the side its rectangle stands along.
#[test]
fn a_street_side_has_one_line_and_a_shallow_parcel_takes_its_depths_room() {
    let mut counts = [0u32; 3];
    for k in 0..3_000u64 {
        counts[usize::from(line_of_key(mix(k)))] += 1;
    }
    assert!(counts.iter().all(|&c| (900..=1_100).contains(&c)), "{counts:?}");
    let h1 = house("house_1");
    let (w, d) = h1.recipe_size();
    let front = street_first(4);
    let mut scratch = RectScratch::default();
    for step in 0..=2u8 {
        let key = key_with_line(step, 7);
        // parcels of several widths on one side, deep enough for 12 m
        for width in [w, w + 3_000, 40_000] {
            let polygon = rectangle(width, d + 8_000);
            let plot = Plot { origin: [0, 0], polygon: &polygon, front: &front };
            let streets = one_side(&polygon, &front, key);
            let on = plot_on(&plot, &streets, KEY, 3, &h1, &mut scratch).unwrap();
            assert_eq!((on.line, on.top), (step, 3), "width {width}");
            assert_eq!(on.layout.gap(), 6_000 + 2_000 * i64::from(step));
            assert_eq!(on.layout.walk(), Walk::Own);
            // R deepened at its place: its street side where the least rectangle's was
            assert_eq!(on.layout.need().depth, d + 2_000 * i64::from(step));
            let need = on.layout.need();
            // origin [0, 0]: the block's frame is the world's
            assert!(rect_stands_in(&polygon, &on.placed.saved, &need, 0));
        }
        // shallow: room for one step and a little, so a 10 m line stands at 8 m; none, at 6 m
        for (spare, top) in [(2_999, 1u8), (1_999, 0), (0, 0)] {
            let polygon = rectangle(w + 1_000, d + spare);
            let plot = Plot { origin: [0, 0], polygon: &polygon, front: &front };
            let streets = one_side(&polygon, &front, key);
            let on = plot_on(&plot, &streets, KEY, 3, &h1, &mut scratch).unwrap();
            assert_eq!((on.top, on.line), (top, step.min(top)), "spare {spare}");
            assert!(on.layout.gap() >= FRONT_GAP_MM);
        }
    }
    // a corner plot fronting two sides: the side its rectangle stands along (the side street's
    // run comes first, a_corner_puts_the_drive_away_from_the_junction), not the other
    let polygon: Vec<Point> =
        vec![[0, 6_000], [6_000, 0], [30_000, 0], [30_000, 40_000], [0, 40_000]];
    let front = vec![true, true, false, false, true];
    let (k_side, k_front) = (key_with_line(0, 100), key_with_line(2, 100));
    let streets = {
        use crate::simulation::parcels::types::{EdgeKind, NO_SIDE, StreetSide};
        let side = |k| StreetSide { start_key: k, end_key: !k, dead_end: false, rim: None };
        BlockInput {
            corners: Vec::new(),
            key: 1,
            outline: polygon.clone(),
            edge_kind: vec![
                EdgeKind::CurbReturn,
                EdgeKind::Street,
                EdgeKind::Land,
                EdgeKind::Land,
                EdgeKind::Street,
            ],
            edge_side: vec![NO_SIDE, 1, NO_SIDE, NO_SIDE, 0],
            sides: vec![side(k_side), side(k_front)],
            built: Vec::new(),
        }
    };
    let plot = Plot { origin: [0, 0], polygon: &polygon, front: &front };
    let on = plot_on(&plot, &streets, KEY, 3, &h1, &mut scratch).unwrap();
    assert_eq!(on.placed.rect.dir, [0, -34_000], "R along the side street");
    assert_eq!(on.line, 0);
    let streets = BlockInput { sides: vec![streets.sides[1], streets.sides[0]], ..streets };
    let on = plot_on(&plot, &streets, KEY, 3, &h1, &mut scratch).unwrap();
    assert_eq!(on.line, 2, "the side street's key now picks 10 m");
}

/// Bar P13s-4 by coordinates: every house of the pack has its court in every form, side-door
/// houses too, as deep as its gap gives (`c = E + (F - 6 m) / 2`), from the band across the
/// front and never past the box's faces; the setback runs `F - c`, at least the validation's
/// least run; a front door's own walk reaches the street from the court, a joined one has none
/// and its way runs down the band; every pad paving 2 m inside `R`. The pads' sizes (the box,
/// the landing and the pad paving's extent in `R`) are printed for the record.
#[test]
fn every_house_has_its_court_in_every_form() {
    for (i, row) in PACK.iter().enumerate() {
        let house = pack_house(i);
        for form in (0..PlotForm::COUNT).map(PlotForm::of_index) {
            let layout = PlotLayout::make(&house, form);
            let (f, c) = (layout.gap(), layout.court_depth());
            assert_eq!(c, LANDING_MM + (f - FRONT_GAP_MM) / 2);
            assert_eq!(layout.setback_run(), f - c);
            assert!(layout.setback_run() as f32 >= SETBACK_MIN_RUN_M * 1000.0);
            let mut rects = Vec::new();
            layout.surfaces(&mut rects);
            let court = rects.iter().find(|s| s.name == "court").expect("a court");
            let [k0, _, k1, _] = layout.building();
            let band = layout.band();
            assert_eq!((court.rect[1], court.rect[3]), (f - c, f), "{}", row.0);
            assert!(court.rect[0] >= k0.min(band[0]) && court.rect[2] <= k1.max(band[2]));
            // the court meets the band
            assert!(court.rect[2] == band[0] || court.rect[0] == band[2], "{}", row.0);
            let walk = rects.iter().find(|s| s.name == "walk");
            let need = layout.need();
            for s in rects.iter().filter(|s| !s.setback) {
                let r = s.rect;
                assert!(
                    r[0] >= 2_000 && r[2] <= need.width - 2_000 && r[1] >= 2_000,
                    "{} {:?}: {} {r:?} within 2 m of R",
                    row.0,
                    form,
                    s.name
                );
            }
            match (row.4, layout.walk()) {
                (DoorFace::Front, Walk::Own) => {
                    let walk = walk.expect("the own walk");
                    assert_eq!((walk.rect[1], walk.rect[3]), (0, f - c));
                    assert!(walk.setback);
                    let ad = layout.door()[0];
                    assert!(court.rect[0] <= ad - 600 && court.rect[2] >= ad + 600, "{}", row.0);
                    assert!(layout.door_way().is_none());
                }
                (DoorFace::Front, Walk::Joined) => {
                    assert!(walk.is_none());
                    let way = layout.door_way().expect("down the drive");
                    assert_eq!(way[3], [(band[0] + band[2]) / 2, 0]);
                    assert!(way[1][1] > f - c && way[1][1] < f, "the turn in the court");
                }
                _ => {
                    assert!(walk.is_none());
                    assert_eq!(layout.walk(), Walk::Own);
                    assert!(layout.door_way().is_some());
                }
            }
            if form.side() == DriveSide::Right && form.walk() == Walk::Own {
                // the pad: the box, the landing in front of it and the pad paving
                let [_, front, _, back] = layout.building();
                let (mut lo, mut hi) = ([k0, front - LANDING_MM], [k1, back]);
                for s in rects.iter().filter(|s| !s.setback) {
                    lo = [lo[0].min(s.rect[0]), lo[1].min(s.rect[1])];
                    hi = [hi[0].max(s.rect[2]), hi[1].max(s.rect[3])];
                }
                let court_area = (court.rect[2] - court.rect[0]) * (court.rect[3] - court.rect[1]);
                eprintln!(
                    "P13S pad {} F {} m: court {} by {} mm ({:.1} m2), pad {} by {} mm, run {} mm",
                    row.0,
                    f / 1_000,
                    court.rect[2] - court.rect[0],
                    court.rect[3] - court.rect[1],
                    court_area as f64 / 1e6,
                    hi[0] - lo[0],
                    hi[1] - lo[1],
                    layout.setback_run()
                );
            }
        }
    }
}

/// Round P13p's cases of the house recipe ([`super::paved`]): every house of the pack in every
/// form it takes (a side door fixes its drive's side, 21.3 step 2 rule i), with its one door and
/// with the service door of the pack copy (round P13m), its path laid.
pub(super) fn paved_forms(out: &mut Vec<super::paved::Paved>) {
    use super::door_paths::tests::DOORS;
    use super::door_paths::{DoorPaths, WalkedDoor};
    for (i, row) in PACK.iter().enumerate() {
        let (name, point, face) = DOORS[i];
        assert_eq!(name, row.0);
        let walked = WalkedDoor {
            name: "back".into(),
            point,
            face,
        };
        for paths in [DoorPaths::default(), DoorPaths::of(vec![walked])] {
            let mut house = pack_house(i);
            let doors = if paths.is_empty() { 1 } else { 2 };
            house.paths = paths;
            let forms = (0..PlotForm::COUNT)
                .map(PlotForm::of_index)
                .filter(|form| match row.4 {
                    DoorFace::Front => true,
                    DoorFace::Right => form.side() == DriveSide::Right,
                    DoorFace::Left => form.side() == DriveSide::Left,
                });
            for form in forms {
                let layout = PlotLayout::make(&house, form);
                let mut rects = Vec::new();
                layout.surfaces(&mut rects);
                let own = rects.len();
                layout.door_paths(&house, &mut rects);
                out.push(super::paved::Paved {
                    name: format!("{} doors {doors} form {}", row.0, form.index()),
                    rects: rects.iter().map(|s| s.rect).collect(),
                    paths: own,
                    building: layout.building(),
                    need: layout.need(),
                });
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The rectangle of a level change (`BUILD-09`).

// A saved rectangle from the world's origin along `dir`.
fn saved_at(dir: Point, along: i64, across: i64) -> SavedSite {
    SavedSite { block_origin: [0, 0], anchor: [0, 0], dir, along, across }
}

fn changed(polygon: &[Point], saved: &SavedSite, w0: PlotNeed, w: PlotNeed) -> Option<SavedSite> {
    level_change_site(polygon, saved, &w0, &w, &mut RectScratch::default())
}

/// `PARCEL-99`: a load's rectangle stands in land whose lines lie up to the 9 mm of
/// `REST_REACH_MM` inside its own, on a straight and on a slanted street, and not in land
/// 10 mm inside; with no reach it stands only in land that holds it.
#[test]
fn a_rectangle_stands_within_the_reach_a_kept_leaf_holds_its_lot() {
    use crate::simulation::parcels::lot::REST_REACH_MM;
    let reach = REST_REACH_MM as i64;
    let need = centred(20_000, 30_000);
    // 3-4-5: a point `t` along the street and `h` into the land, both whole multiples of 5
    for (dir, at) in [
        ([1_000, 0], (|t, h| [t, h]) as fn(i64, i64) -> Point),
        ([400, 300], |t, h| [(4 * t - 3 * h) / 5, (3 * t + 4 * h) / 5]),
    ] {
        // the frame's unit is the direction's length: the rectangle starts at the origin
        let saved = saved_at(dir, 0, 0);
        let land = |cut: i64| {
            let (w, d) = (20_000, 30_000);
            [[cut, cut], [w - cut, cut], [w - cut, d - cut], [cut, d - cut]].map(|[t, h]| at(t, h))
        };
        assert!(rect_stands_in(&land(0), &saved, &need, 0), "{dir:?}: its own land");
        assert!(!rect_stands_in(&land(5), &saved, &need, 0), "{dir:?}: the exact test");
        assert!(rect_stands_in(&land(5), &saved, &need, reach), "{dir:?}: within the reach");
        assert!(!rect_stands_in(&land(10), &saved, &need, reach), "{dir:?}: beyond it");
    }
}

/// The design's thresholds: on a parcel square to the street the target stands from its own
/// width on, to the millimetre, where the first placement of its size stands; from the old corner
/// the same parcel needs twice the target's width less the standing one.
#[test]
fn a_level_change_keeps_the_middle_and_stands_from_the_targets_own_width() {
    let mut scratch = RectScratch::default();
    let front = street_first(4);
    for (w0, w) in [(16_081, 22_601), (17_701, 20_201)] {
        let (d0, d) = (24_000, 26_000);
        for (width, stands) in [(w, true), (w - 1, false), (w + 1, true), (2 * w - w0, true)] {
            let polygon = rectangle(width, 40_000);
            let plot = Plot { origin: [0, 0], polygon: &polygon, front: &front };
            let place = |w, d, scratch: &mut RectScratch| {
                first_taken(&plot, (w, d), |r| SavedSite::of([0, 0], &r), |_| true, scratch)
            };
            let saved = place(w0, d0, &mut scratch).unwrap();
            let site = changed(&polygon, &saved, centred(w0, d0), centred(w, d));
            assert_eq!(site.is_some(), stands, "{w0} to {w} on {width}");
            // the middle of the standing rectangle and a new house's, each half a unit off at most
            if let (Some(site), Some(new)) = (site, place(w, d, &mut scratch)) {
                assert!((site.along - new.along).abs() <= 1, "{w0} to {w} on {width}");
            }
            let corner = rect_stands_in(&polygon, &saved, &centred(w, d), 0);
            assert_eq!(corner, width >= 2 * w - w0, "from the old corner on {width}");
        }
    }
}

/// Off the parcel's middle the rectangle moves only as far as the side line asks; beside a
/// slanted side a deeper target moves away from it; one no larger stands without a test, land
/// under it or not.
#[test]
fn a_level_change_off_the_middle_moves_only_as_far_as_the_parcel_asks() {
    let polygon = rectangle(30, 40);
    let at = |along| saved_at([1, 0], along, 0);
    let to = |along, w0, w| changed(&polygon, &at(along), centred(w0, 20), centred(w, 20));
    assert_eq!(to(10, 10, 16), Some(at(7)), "the middle");
    assert_eq!(to(1, 10, 16), Some(at(0)), "the low side line");
    assert_eq!(to(19, 10, 16), Some(at(14)), "the high side line");
    assert_eq!(to(10, 10, 31), None);
    assert_eq!(to(10, 16, 10), Some(at(13)), "a narrower target");
    assert_eq!(to(10, 10, 15), Some(at(7)), "the start rounded down");
    assert_eq!(to(-50, 16, 10), Some(at(-47)), "no larger: no test");
    // the low side leans in: at 20 back it stands at 10, at 24 back at 12, at 30 back at 15
    let leaning: Vec<Point> = vec![[0, 0], [60, 0], [60, 60], [30, 60]];
    let deeper = |depth| changed(&leaning, &at(14), centred(20, 20), centred(26, depth));
    assert_eq!(deeper(20), Some(at(11)), "the middle");
    assert_eq!(deeper(24), Some(at(12)), "in from the leaning side");
    assert_eq!(deeper(30), None, "past the standing rectangle");
}

/// Every start against the exact test, on small land with slanted sides and notches: the site is
/// the start nearest the kept middle, the lower of two, of all that stand while covering the
/// standing width; so every change that stands from the old corner stands (bar 2).
#[test]
fn a_level_changes_place_is_the_nearest_of_every_start_the_exact_test_takes() {
    let shapes: [Vec<Point>; 5] = [
        vec![[0, 0], [40, 0], [40, 30], [0, 30]],
        vec![[0, 0], [40, 0], [33, 30], [9, 30]],
        vec![[0, 0], [40, 0], [47, 30], [-5, 31]],
        // a notch from behind, 17 to 19 along
        vec![[0, 0], [40, 0], [40, 30], [19, 30], [19, 11], [17, 11], [17, 30], [0, 30]],
        vec![[0, 0], [21, -2], [40, 0], [40, 30], [23, 26], [0, 30]],
    ];
    let (mut stood, mut moved, mut none) = (0, 0, 0);
    for polygon in &shapes {
        for dir in [[1, 0], [2, 1], [40, 0]] {
            let scale = crate::simulation::parcels::geom::isqrt(
                (dir[0] * dir[0] + dir[1] * dir[1]) as u128,
            ) as i64;
            for along in (-2..36).map(|t| t * scale) {
                for (across, w0, w, d) in [
                    (0, 8, 13, 9),
                    (0, 9, 16, 14),
                    (0, 12, 12, 20),
                    (2 * scale, 14, 9, 20),
                    (scale, 7, 30, 12),
                ] {
                    let saved = saved_at(dir, along, across);
                    let (standing, need) = (centred(w0, 8), centred(w, d));
                    let site = changed(polygon, &saved, standing, need);
                    let far = along + (saved.rect(&standing).width - saved.rect(&need).width) as i64;
                    let want = (along + far).div_euclid(2);
                    let stands =
                        |t: i64| rect_stands_in(polygon, &saved_at(dir, t, across), &need, 0);
                    let best = (along.min(far)..=along.max(far))
                        .filter(|&t| stands(t))
                        .min_by_key(|&t| ((t - want).abs(), t));
                    assert_eq!(site.map(|s| s.along), best, "{polygon:?} {saved:?} {need:?}");
                    if stands(along) {
                        stood += 1;
                        assert!(site.is_some(), "it stood from the old corner");
                    }
                    moved += usize::from(best.is_some_and(|t| t != want));
                    none += usize::from(best.is_none());
                }
            }
        }
    }
    assert!(stood > 100 && moved > 100 && none > 100, "{stood} {moved} {none}");
}
