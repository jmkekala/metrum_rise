// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `plot::tests` that other test modules use too.

use crate::simulation::parcels::plot::{DoorFace, DriveSide};
use crate::simulation::parcels::plot::form::PlotForm;
use crate::simulation::parcels::plot::inputs::HouseInputs;
use crate::simulation::parcels::plot::layout::PlotLayout;
use crate::simulation::parcels::types::BlockInput;

/// Every point of a layout's site in asset-local millimetres: the surfaces' corners, the
/// Driveway, each place's corners, the door way and the stop ways.
pub(super) fn layout_points(layout: &PlotLayout) -> Vec<[i64; 2]> {
    frame_points(layout)
        .iter()
        .map(|&p| layout.local_mm(p))
        .collect()
}

// The same points in R's frame.
pub(super) fn frame_points(layout: &PlotLayout) -> Vec<[i64; 2]> {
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

pub(super) fn pack_house(i: usize) -> HouseInputs {
    let (_, lo, hi, door, face) = PACK[i];
    HouseInputs::of([0, 1], lo, hi, door, face, 1)
}

pub(super) fn house(name: &str) -> HouseInputs {
    pack_house(PACK.iter().position(|row| row.0 == name).expect("a house"))
}

/// The pack's houses as read from the pack equal [`PACK`].
pub(super) fn assert_pack_table(houses: &[crate::simulation::parcels::plot::price_fixtures::PackHouse]) {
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

/// Round P13p's cases of the house recipe ([`super::paved`]): every house of the pack in every
/// form it takes (a side door fixes its drive's side, 21.3 step 2 rule i), with its one door and
/// with the service door of the pack copy (round P13m), its path laid.
pub(super) fn paved_forms(out: &mut Vec<crate::simulation::parcels::plot::paved_fixtures::Paved>) {
    use super::door_paths::fixtures::DOORS;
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
                out.push(crate::simulation::parcels::plot::paved_fixtures::Paved {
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
