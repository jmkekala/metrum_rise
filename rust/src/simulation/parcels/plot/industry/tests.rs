// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the industry recipe (`docs/parcels.md` section 21.4, "Industry") by coordinates: both
//! factories of the Kuopio pack on a plain parcel (the inputs as the pack gives them, [`PACK`],
//! checked against the pack itself by the ignored price list), the loading door on the right and
//! on the left face, on both, on the front (the shop recipe's lane), on the back (refused), a
//! corner, a joined plot, a much larger parcel, just large enough and one millimetre less, the
//! layout made again from its saved form, the border, determinism, and every placed layout
//! through the lot proof's stage A geometry as it would read it, in integers.

use super::super::border::{BorderScratch, border_stretches};
use super::super::shops::tests::{
    corridor, covered, overlaps, plot, rectangle, square, street_first,
};
use super::super::shops::{
    BAY_LENGTH_MM, BAY_WIDTH_MM, DOCK_WALL_CLEARANCE_MM, SETBACK_RUN_MM, ShopInputs, ShopLayout,
};
use super::*;
use crate::assets::asset::validation::SETBACK_MIN_RUN_M;
use crate::assets::asset::{BayStand, PlotNeed};
use crate::assets::{AnchorType, AssetManifest, AssetRegistry};
use crate::simulation::parcels::place::tests::check_site;
use crate::simulation::parcels::types::Point;
use crate::simulation::parking::validation::ProofClass;

// id, box low corner, box high corner, door, places, loading doors on the front, left, right
type PackRow = (
    &'static str,
    [i64; 2],
    [i64; 2],
    [i64; 2],
    u8,
    [Option<[i64; 2]>; 3],
);

/// The Kuopio pack's factories (0.3.1, read on 2026-12-08): id, building box `[A0, B0]`, `[A1,
/// B1]`, the main door, the places (one shift's crew) and the loading doors on the
/// front, left and right faces, in the need's frame from the asset's origin, millimetres. Both
/// front `+Z`; their main doors open on the front face.
pub(super) const PACK: [PackRow; 2] = [
    (
        "food_processing_factory_1",
        [-14_300, -8_825],
        [28_300, 19_425],
        [13_500, -3_700],
        8,
        [None, Some([-14_400, 3_800]), None],
    ),
    (
        "machinery_factory_1",
        [-24_984, -5_594],
        [7_984, 20_000],
        [-12_600, -4_094],
        6,
        [None, None, Some([8_000, 6_600])],
    ),
];

fn pack_factory(i: usize) -> IndustryInputs {
    let (_, lo, hi, door, places, doors) = PACK[i];
    IndustryInputs::of(lo, hi, door, places, doors)
}

fn factory(name: &str) -> IndustryInputs {
    pack_factory(
        PACK.iter()
            .position(|row| row.0 == name)
            .expect("a factory"),
    )
}

/// The recipe rectangle `W x D` of each factory of [`PACK`], by name: what the landing cut's
/// record reads (`docs/parcels.md` section 20.28).
pub(crate) fn pack_needs() -> Vec<(&'static str, i64, i64)> {
    (0..PACK.len())
        .map(|i| {
            let need = IndustryLayout::make(&pack_factory(i)).need();
            (PACK[i].0, need.width, need.depth)
        })
        .collect()
}

/// The pack's factories as read from the pack equal [`PACK`].
pub(super) fn assert_pack_table(factories: &[super::price::PackFactory]) {
    assert_eq!(factories.len(), PACK.len());
    for (f, row) in factories.iter().zip(PACK) {
        assert!(f.id.ends_with(&format!(".{}", row.0)), "{} {}", f.id, row.0);
        let i = &f.inputs;
        let m = &i.main;
        assert_eq!(
            (m.front, m.box_lo, m.box_hi, m.door, m.places),
            ([0, 1], row.1, row.2, row.3, row.4),
            "{}",
            f.id
        );
        assert_eq!([m.dock, i.sides[0], i.sides[1]], row.5, "{}", f.id);
    }
}

fn corners(r: [i64; 4]) -> [[i64; 2]; 4] {
    [[r[0], r[1]], [r[2], r[1]], [r[2], r[3]], [r[0], r[3]]]
}

/// Every point of a layout's site in asset-local millimetres: the surfaces' corners, the
/// Driveways and gates, each place's and each bay's corners, the door way and the stop ways.
pub(super) fn layout_points(layout: &IndustryLayout) -> Vec<[i64; 2]> {
    frame_points(layout)
        .iter()
        .map(|&p| layout.local_mm(p))
        .collect()
}

// The same points in R's frame.
fn frame_points(layout: &IndustryLayout) -> Vec<[i64; 2]> {
    let mut rects = Vec::new();
    layout.surfaces(&mut rects);
    let mut points = Vec::new();
    for s in &rects {
        points.extend(corners(s.rect));
    }
    for i in 0..layout.places() {
        points.extend(corners(layout.place(i).0));
        points.extend(layout.stop_way(i));
    }
    for g in 0..layout.aisles() {
        points.push(layout.driveway(g).0);
    }
    for dock in layout.docks() {
        points.extend(corners(dock.bay));
        points.extend([dock.gate, dock.entry, dock.approach, dock.aisle_point]);
    }
    points.extend(layout.door_way());
    points
}

fn on(
    polygon: &[Point],
    front: &[bool],
    factory: &IndustryInputs,
) -> Result<IndustryOnLand, IndustryRefusal> {
    plot_industry_on(&plot(polygon, front), factory, &mut RectScratch::default())
}

// The lot proof's stage A as `validate_bay` reads it (`parking/validation.rs`), on the layout in
// R's frame: every place through its aisle's Driveway (as the shop recipe's tests prove it), and
// every dock through its own gate: the bay at least the truck's least bay, on paving, clear of
// the building, the places and the other bays; each leg's corridor (2.6 m wide, the leg plus a
// truck's length) on paving and clear the same way; the approach straight on from the gate
// (`turn_at_gate` is false for a truck, so no square there); at the aisle point, a side dock's
// square turn needs the 8.45 m envelope, paved and clear, a front dock's way is one line. Shapes
// leaving `R` on the street side (the gates' legs over the verge) are clipped to `b >= 0`. The box
// is the model's whole box, stricter than the walls the proof reads.
fn assert_proof_geometry(layout: &IndustryLayout) {
    let mut rects = Vec::new();
    layout.surfaces(&mut rects);
    let paving: Vec<[i64; 4]> = rects.iter().map(|s| s.rect).collect();
    let building = layout.building();
    let places: Vec<[i64; 4]> = (0..layout.places()).map(|i| layout.place(i).0).collect();
    let docks: Vec<IndustryDock> = layout.docks().collect();
    let clip = |r: [i64; 4]| [r[0], r[1].max(0), r[2], r[3]];
    // `others` the bays a shape may not meet besides the building
    // a front bay behind the box's face stands in a recess (`PARCEL-93`): the box less it
    let structure: Vec<[i64; 4]> = match docks.iter().find(|d| d.face == DockFace::Front) {
        Some(d) if d.bay[3] > building[1] => {
            let ([x0, y0, x1, y1], [b0, _, b1, end]) = (building, d.bay);
            vec![[x0, y0, b0, y1], [b1, y0, x1, y1], [b0, end, b1, y1]]
        }
        _ => vec![building],
    };
    let clear = |r: [i64; 4], others: &[[i64; 4]], what: &str| {
        let r = clip(r);
        assert!(covered(r, &paving), "{what} {r:?} leaves the paving");
        for wall in &structure {
            assert!(!overlaps(r, *wall), "{what} {r:?} meets the building");
        }
        for (k, p) in others.iter().enumerate() {
            assert!(!overlaps(r, *p), "{what} {r:?} meets bay {k} {p:?}");
        }
    };
    let car = ProofClass::Car.proof();
    let (cw, cr, env) = (
        f64::from(car.body_width) * 1000.0,
        f64::from(car.body_length) * 500.0,
        f64::from(car.turn_envelope) * 1000.0,
    );
    let lead = (f64::from(car.lead) * 1000.0) as i64;
    for g in (0..layout.aisles()).filter(|_| !layout.joined()) {
        let (at, width) = layout.driveway(g);
        assert!(width as f32 >= car.min_gate * 1000.0);
        let approach = [at[0], lead];
        clear(square(approach, env), &places, "the approach's square");
        clear(
            corridor([at[0], -1], approach, cw, cr),
            &places,
            "the gate's leg",
        );
    }
    for i in 0..layout.places() {
        let (r, g) = layout.place(i);
        let (anchor, sign) = layout.place_anchor(i);
        let k = usize::from(i);
        let others: Vec<[i64; 4]> = (places.iter().enumerate())
            .filter(|&(j, _)| j != k)
            .map(|(_, p)| *p)
            .collect();
        assert!((r[2] - r[0]) as f32 >= car.min_bay[1] * 1000.0, "place {i}");
        assert!((r[3] - r[1]) as f32 >= car.min_bay[0] * 1000.0, "place {i}");
        clear(r, &others, "a place");
        let centre = [anchor[0] + sign * (r[2] - r[0]) / 2, anchor[1]];
        // one gate (round P13t): the place's own route from the dock's gate, every leg's
        // corridor and the square at every bend on paving and clear
        if let Some(route) = layout.route_in(i) {
            let gate = docks[0].gate[0];
            let points = [[[gate, -1]].as_slice(), &route, &[centre]].concat();
            for leg in points.windows(2) {
                clear(corridor(leg[0], leg[1], cw, cr), &others, "a leg of the own route");
            }
            for &bend in &route {
                clear(square(bend, env), &others, "a bend of the own route");
            }
            continue;
        }
        let aisle_point = [anchor[0] - sign * lead, anchor[1]];
        let approach = [layout.driveway(g).0[0], lead];
        clear(
            corridor(approach, aisle_point, cw, cr),
            &others,
            "the way to the place's front",
        );
        clear(
            corridor(aisle_point, centre, cw, cr),
            &others,
            "the way into the place",
        );
        clear(square(aisle_point, env), &others, "the turn into the place");
    }
    let truck = ProofClass::Freight.proof();
    let (tw, tr, tenv) = (
        f64::from(truck.body_width) * 1000.0,
        f64::from(truck.body_length) * 500.0,
        f64::from(truck.turn_envelope) * 1000.0,
    );
    let tlead = (f64::from(truck.lead) * 1000.0) as i64;
    assert_eq!((tlead, tenv.round() as i64), (TRUCK_LEAD_MM, TURN_ENVELOPE_MM));
    assert!(!truck.turn_at_gate);
    for (k, dock) in docks.iter().enumerate() {
        // the truck's shapes keep off the places and the other docks' bays
        let mut others = places.clone();
        others.extend(
            (docks.iter().enumerate())
                .filter(|&(j, _)| j != k)
                .map(|(_, d)| d.bay),
        );
        let (lane, bay) = (dock.lane, dock.bay);
        assert!((lane[2] - lane[0]) as f32 >= truck.min_gate * 1000.0);
        let (bw, bl) = match dock.face {
            DockFace::Front => (bay[2] - bay[0], bay[3] - bay[1]),
            _ => (bay[3] - bay[1], bay[2] - bay[0]),
        };
        assert_eq!((bw, bl), (BAY_WIDTH_MM, BAY_LENGTH_MM));
        assert!(bw as f32 >= truck.min_bay[0] * 1000.0 && bl as f32 >= truck.min_bay[1] * 1000.0);
        clear(bay, &others, "the bay");
        // stage A's points: the derived aisle point one lead before the entry, the stop at the
        // bay's middle, the approach one lead inside the gate
        let f = dock.forward;
        let centre = [
            dock.entry[0] + f[0] * BAY_LENGTH_MM / 2,
            dock.entry[1] + f[1] * BAY_LENGTH_MM / 2,
        ];
        assert_eq!(
            dock.aisle_point,
            [dock.entry[0] - f[0] * tlead, dock.entry[1] - f[1] * tlead]
        );
        assert_eq!(dock.approach, [dock.gate[0], tlead]);
        assert_eq!(dock.gate[1], 0);
        // the bay's far end is the loading door
        assert_eq!(
            dock.door,
            [
                dock.entry[0] + f[0] * BAY_LENGTH_MM,
                dock.entry[1] + f[1] * BAY_LENGTH_MM
            ]
        );
        // straight on from the gate: the aisle point on the gate's line, further in
        assert_eq!(dock.aisle_point[0], dock.gate[0]);
        assert!(dock.aisle_point[1] - dock.approach[1] >= 100);
        for (p, q) in [
            ([dock.gate[0], -1], dock.approach),
            (dock.approach, dock.aisle_point),
            (dock.aisle_point, centre),
        ] {
            clear(corridor(p, q, tw, tr), &others, "the truck's way");
        }
        match dock.face {
            // one straight line: no bend, so no square
            DockFace::Front => assert_eq!(f, [0, 1]),
            // a square turn at the aisle point (cos 0, under the 15 degree bend's 0.966): the
            // envelope centred there, squared to the bay
            _ => {
                assert_eq!(f[1], 0);
                clear(square(dock.aisle_point, tenv), &others, "the truck's turn");
            }
        }
    }
}

// Places `factory` and checks everything that needs no allocator: `R` and every point of the
// site inside the plot (`check_site`), and the layout (`assert_layout`).
fn placed(polygon: &[Point], front: &[bool], factory: &IndustryInputs) -> IndustryOnLand {
    let land = on(polygon, front, factory).expect("the factory takes the plot");
    let layout = &land.layout;
    let need = layout.need();
    if let Err(why) = check_site(
        &plot(polygon, front),
        &need,
        &land.placed,
        &layout_points(layout),
    ) {
        panic!("{why}");
    }
    assert_layout(layout);
    land
}

// Every point inside `R`; the setback surfaces on the street line and at least
// `SETBACK_MIN_RUN_M` long, the pad's paving at least the setback run in and 2 m inside `R`'s
// sides and back; no two surfaces overlapping; the box on paving (round P13n: every face and
// every door, stated or not, on the yard); the lot proof's geometry.
fn assert_layout(layout: &IndustryLayout) {
    let need = layout.need();
    for p in frame_points(layout) {
        assert!(
            (0..=need.width).contains(&p[0]) && (0..=need.depth).contains(&p[1]),
            "{p:?} outside R"
        );
    }
    let mut rects = Vec::new();
    layout.surfaces(&mut rects);
    for (k, s) in rects.iter().enumerate() {
        if s.setback {
            assert_eq!(s.rect[1], 0, "{} off the street line", s.name);
            assert!((s.rect[3] - s.rect[1]) as f32 >= SETBACK_MIN_RUN_M * 1000.0);
        } else {
            let inside = s.rect[0] >= 2_000
                && s.rect[2] <= need.width - 2_000
                && s.rect[1] >= SETBACK_RUN_MM
                && s.rect[3] <= need.depth - 2_000;
            assert!(inside, "{} {:?} within 2 m of R's side", s.name, s.rect);
        }
        for t in &rects[k + 1..] {
            assert!(!overlaps(s.rect, t.rect), "{} meets {}", s.name, t.name);
        }
    }
    let paving: Vec<[i64; 4]> = rects.iter().map(|s| s.rect).collect();
    assert!(covered(layout.building(), &paving), "the box off the paving");
    assert_proof_geometry(layout);
}

// The factory turned about `a` (its doors' faces swapped): `[A0, A1] -> [-A1, -A0]`.
fn mirror(f: &IndustryInputs) -> IndustryInputs {
    let m = &f.main;
    let flip = |p: Option<[i64; 2]>| p.map(|[a, b]| [-a, b]);
    IndustryInputs::of(
        [-m.box_hi[0], m.box_lo[1]],
        [-m.box_lo[0], m.box_hi[1]],
        [-m.door[0], m.door[1]],
        m.places,
        [flip(m.dock), flip(f.sides[1]), flip(f.sides[0])],
    )
}

#[test]
fn both_factories_of_the_pack_take_a_plain_parcel() {
    // name, R, front gap, columns and rows, the court's left edge, the docks' faces and gates
    type Row = (&'static str, (i64, i64), i64, (u8, u8), i64, DockFace, i64);
    let expected: [Row; 2] = [
        (
            "food_processing_factory_1",
            (65_175, 49_750),
            15_000,
            (2, 4),
            31_875,
            DockFace::Left,
            6_225,
        ),
        (
            "machinery_factory_1",
            (55_459, 44_594),
            12_500,
            (2, 3),
            12_484,
            DockFace::Right,
            49_234,
        ),
    ];
    let (polygon, front) = (rectangle(90_000, 80_000), street_first(4));
    for (i, (row, want)) in PACK.iter().zip(expected).enumerate() {
        assert_eq!(row.0, want.0);
        let f = pack_factory(i);
        let land = placed(&polygon, &front, &f);
        let layout = land.layout;
        let need = layout.need();
        assert_eq!((need.width, need.depth), want.1, "{}", row.0);
        assert_eq!(layout.front_gap(), want.2, "{}", row.0);
        assert_eq!(layout.court_size(), want.3, "{}", row.0);
        assert_eq!(layout.court()[0], want.4, "{}", row.0);
        let docks: Vec<IndustryDock> = layout.docks().collect();
        assert_eq!(docks.len(), 1);
        assert_eq!(
            (docks[0].face, docks[0].gate[0]),
            (want.5, want.6),
            "{}",
            row.0
        );
        // the building's front face at the front gap, the doors where the asset has them
        let (w, d) = f.main.size();
        let k = layout.building();
        assert_eq!((k[1], k[2] - k[0], k[3] - k[1]), (want.2, w, d));
        let origin = need.origin;
        assert_eq!(layout.door(), [origin[0] + row.3[0], origin[1] + row.3[1]]);
        let door = row.5.iter().flatten().next().expect("a loading door");
        assert_eq!(docks[0].door, [origin[0] + door[0], origin[1] + door[1]]);
        // R centred on the 90 m street
        assert_eq!(land.placed.rect.dir, [90_000, 0]);
        assert_eq!(
            land.placed.rect.along,
            i128::from((90_000 - need.width) * 90_000 / 2)
        );
    }
}

#[test]
fn the_machinery_factory_by_coordinates() {
    let layout = IndustryLayout::make(&factory("machinery_factory_1"));
    // the box's left end 4 m in (its 2 m apron and 2 m of land), the court centred on it: two
    // columns of three rows and the aisle between them
    assert_eq!(layout.building(), [4_000, 12_500, 36_968, 38_094]);
    assert_eq!(layout.court(), [12_484, 3_750, 28_484, 12_500]);
    assert_eq!(layout.aisle(0), [17_484, 0, 23_484, 12_500]);
    assert_eq!(layout.place(0), ([12_484, 8_750, 17_484, 11_250], 0));
    assert_eq!(layout.place_anchor(0), ([17_484, 10_000], -1));
    assert_eq!(layout.place(2), ([12_484, 3_750, 17_484, 6_250], 0));
    assert_eq!(layout.place(3), ([23_484, 8_750, 28_484, 11_250], 0));
    assert_eq!(layout.place_anchor(3), ([23_484, 10_000], 1));
    assert_eq!(layout.driveway(0), ([20_484, 0], 6_000));
    // the main door 1.5 m behind the face, its walk along the face to the aisle
    assert_eq!(layout.door(), [16_384, 14_000]);
    assert_eq!(
        layout.door_way(),
        [
            [16_384, 14_000],
            [16_384, 11_900],
            [20_484, 11_900],
            [20_484, 0]
        ]
    );
    assert_eq!(
        layout.stop_way(0),
        [
            [14_984, 10_000],
            [20_484, 10_000],
            [20_484, 11_900],
            [16_384, 11_900],
            [16_384, 14_000]
        ]
    );
    // the right side yard: the loading door 16 mm outside the box's face; the bay square to the
    // wall, the aisle point 12.25 m out level with the door, the gate on its line
    let docks: Vec<IndustryDock> = layout.docks().collect();
    assert_eq!(
        docks,
        [IndustryDock {
            face: DockFace::Right,
            door: [36_984, 24_694],
            gate: [49_234, 0],
            lane: [46_984, 0, 51_484, 20_469],
            yard: Some([36_968, 20_469, 53_459, 28_919]),
            bay: [36_984, 22_944, 44_984, 26_444],
            entry: [44_984, 24_694],
            forward: [-1, 0],
            approach: [49_234, 4_250],
            aisle_point: [49_234, 24_694],
        }]
    );
    // the side yard's far side 2 m inside R; the yard from the court's rows (at the run) over
    // the box and its left apron to the back yard, 4.5 m behind the box
    assert_eq!(layout.need().width - 2_000, 53_459);
    assert_eq!(layout.yard(), [2_000, 3_750, 53_459, 42_594]);
    assert_eq!(layout.need().depth - 2_000, 42_594);
    let mut rects = Vec::new();
    layout.surfaces(&mut rects);
    let named: Vec<(&str, [i64; 4], bool)> =
        rects.iter().map(|s| (s.name, s.rect, s.setback)).collect();
    assert_eq!(
        named,
        [
            ("aisle", [17_484, 0, 23_484, 3_750], true),
            ("lane", [46_984, 0, 51_484, 3_750], true),
            ("yard", [2_000, 3_750, 53_459, 11_300], false),
            ("yard", [2_000, 11_300, 12_484, 12_500], false),
            ("yard", [28_484, 11_300, 53_459, 12_500], false),
            ("yard", [2_000, 12_500, 15_784, 14_000], false),
            ("yard", [16_984, 12_500, 53_459, 14_000], false),
            ("yard", [2_000, 14_000, 53_459, 42_594], false),
            ("front path", [12_484, 11_300, 28_484, 12_500], false),
            ("porch", [15_784, 12_500, 16_984, 14_000], false),
        ]
    );
    assert_layout(&layout);
}

#[test]
fn the_food_factory_by_coordinates() {
    let layout = IndustryLayout::make(&factory("food_processing_factory_1"));
    // the left side yard 16.575 m wide from the box's face sets R's left side
    assert_eq!(layout.building(), [18_575, 15_000, 61_175, 43_250]);
    assert_eq!(layout.court(), [31_875, 3_750, 47_875, 15_000]);
    assert_eq!(layout.door(), [46_375, 20_125]);
    let docks: Vec<IndustryDock> = layout.docks().collect();
    assert_eq!(
        docks,
        [IndustryDock {
            face: DockFace::Left,
            door: [18_475, 27_625],
            gate: [6_225, 0],
            lane: [3_975, 0, 8_475, 23_400],
            yard: Some([2_000, 23_400, 18_575, 31_850]),
            bay: [10_475, 25_875, 18_475, 29_375],
            entry: [10_475, 27_625],
            forward: [1, 0],
            approach: [6_225, 4_250],
            aisle_point: [6_225, 27_625],
        }]
    );
    // the yard from the court's rows (at the run) over the box and its right apron to the back
    // yard, 4.5 m behind the box
    assert_eq!(layout.yard(), [2_000, 3_750, 63_175, 47_750]);
    assert_eq!(
        (layout.need().width, layout.need().depth),
        (65_175, 49_750)
    );
    let mut rects = Vec::new();
    layout.surfaces(&mut rects);
    let named: Vec<(&str, [i64; 4], bool)> =
        rects.iter().map(|s| (s.name, s.rect, s.setback)).collect();
    assert_eq!(
        named,
        [
            ("aisle", [36_875, 0, 42_875, 3_750], true),
            ("lane", [3_975, 0, 8_475, 3_750], true),
            ("yard", [2_000, 3_750, 63_175, 13_800], false),
            ("yard", [2_000, 13_800, 31_875, 15_000], false),
            ("yard", [47_875, 13_800, 63_175, 15_000], false),
            ("yard", [2_000, 15_000, 45_775, 20_125], false),
            ("yard", [46_975, 15_000, 63_175, 20_125], false),
            ("yard", [2_000, 20_125, 63_175, 47_750], false),
            ("front path", [31_875, 13_800, 47_875, 15_000], false),
            ("porch", [45_775, 15_000, 46_975, 20_125], false),
        ]
    );
    assert_eq!(
        layout.door_way(),
        [
            [46_375, 20_125],
            [46_375, 14_400],
            [39_875, 14_400],
            [39_875, 0]
        ]
    );
    assert_layout(&layout);
}

#[test]
fn a_door_on_the_left_face_is_the_right_faces_mirror() {
    let machinery = factory("machinery_factory_1");
    let (r, l) = (
        IndustryLayout::make(&machinery),
        IndustryLayout::make(&mirror(&machinery)),
    );
    let width = r.need().width;
    assert_eq!(
        l.need(),
        PlotNeed {
            origin: [width - r.need().origin[0], r.need().origin[1]],
            ..r.need()
        }
    );
    let flip = |x: [i64; 4]| [width - x[2], x[1], width - x[0], x[3]];
    let at = |p: [i64; 2]| [width - p[0], p[1]];
    assert_eq!(l.building(), flip(r.building()));
    assert_eq!(l.court(), flip(r.court()));
    let (dr, dl) = (r.docks().next().unwrap(), l.docks().next().unwrap());
    assert_eq!(dl.face, DockFace::Left);
    assert_eq!(dl.yard.map(flip), dr.yard);
    assert_eq!(
        (
            flip(dl.bay),
            flip(dl.lane),
            at(dl.gate),
            at(dl.entry),
            at(dl.aisle_point)
        ),
        (dr.bay, dr.lane, dr.gate, dr.entry, dr.aisle_point)
    );
    assert_eq!(dl.forward, [1, 0]);
    placed(
        &rectangle(60_000, 50_000),
        &street_first(4),
        &mirror(&machinery),
    );
}

#[test]
fn doors_on_both_side_faces_take_an_apron_each() {
    let m = factory("machinery_factory_1").main;
    let both = IndustryInputs::of(
        m.box_lo,
        m.box_hi,
        m.door,
        m.places,
        [None, Some([m.box_lo[0], 6_600]), Some([8_000, 6_600])],
    );
    let layout = IndustryLayout::make(&both);
    // the left apron 16.475 m from the face sets R's left side: the box's left end 18.475 m in
    assert_eq!(layout.need().width, 69_934);
    assert_eq!(layout.building()[0], 18_475);
    let docks: Vec<IndustryDock> = layout.docks().collect();
    assert_eq!(
        docks.iter().map(|d| (d.face, d.gate)).collect::<Vec<_>>(),
        [(DockFace::Left, [6_225, 0]), (DockFace::Right, [63_709, 0])]
    );
    // two gates and two bays among the anchors, in the docks' order
    let site = layout.to_site(&both);
    let gates: Vec<&str> = (site.anchors.iter())
        .filter(|a| a.vehicle_class.as_deref() == Some("freight"))
        .map(|a| a.name.as_str())
        .collect();
    assert_eq!(gates, ["gate", "gate", "dock", "dock"]);
    placed(&rectangle(80_000, 60_000), &street_first(4), &both);
    // a court wider than the box between two aprons is refused
    let (_, wide) = IndustryInputs::unchecked(
        [-5_000, 0],
        [5_000, 20_000],
        [0, 0],
        8,
        [None, Some([-5_000, 10_000]), Some([5_000, 10_000])],
    );
    assert_eq!(wide, Err(IndustryRefusal::Court));
}

#[test]
fn a_door_on_the_front_face_takes_the_shop_recipes_dock_lane() {
    // the machinery factory with its loading door on the front face instead, 7.4 m left of its
    // main door: the court, the lane, the bay and the ways are the shop recipe's, moved by the
    // apron on the box's left (round P13n); the paving is the factory's yard
    let m = factory("machinery_factory_1").main;
    let door = [-20_000, m.box_lo[1]];
    let f = IndustryInputs::of(
        m.box_lo,
        m.box_hi,
        m.door,
        m.places,
        [Some(door), None, None],
    );
    let shop = ShopLayout::make(&ShopInputs::of(
        m.box_lo,
        m.box_hi,
        m.door,
        m.places,
        Some(door),
    ));
    let layout = IndustryLayout::make(&f);
    let dx = layout.building()[0] - shop.building()[0];
    let r = |x: [i64; 4]| [x[0] + dx, x[1], x[2] + dx, x[3]];
    let p = |x: [i64; 2]| [x[0] + dx, x[1]];
    assert_eq!(dx, 2_000, "the lane lies within the box's span: the apron sets R's left side");
    assert_eq!(
        (
            layout.building(),
            layout.court(),
            layout.door(),
            layout.door_way()
        ),
        (
            r(shop.building()),
            r(shop.court()),
            p(shop.door()),
            shop.door_way().map(p)
        )
    );
    let dock = layout.docks().next().expect("a dock");
    assert_eq!(dock.face, DockFace::Front);
    assert_eq!(Some(dock.lane), shop.lane().map(r));
    assert_eq!(Some(dock.entry), shop.bay_anchor().map(p));
    assert_eq!(Some(dock.door), shop.loading_door().map(p));
    assert_eq!(dock.yard, None);
    // R 2 m wider on each side (the aprons) and deeper by the back yard less the rear gap's 1 m
    let (need, shop_need) = (layout.need(), shop.need());
    assert_eq!(
        (need.width - shop_need.width, need.depth - shop_need.depth),
        (4_000, 3_500)
    );
    placed(&rectangle(60_000, 60_000), &street_first(4), &f);
}

#[test]
fn a_factory_without_a_loading_door_has_no_dock() {
    let m = factory("food_processing_factory_1").main;
    let f = IndustryInputs::of(m.box_lo, m.box_hi, m.door, m.places, [None; 3]);
    let layout = IndustryLayout::make(&f);
    // the shop recipe's court, centred on the box, the goods at the kerb stop; the box 2 m
    // further in (its apron)
    let shop = ShopLayout::make(&ShopInputs::of(m.box_lo, m.box_hi, m.door, m.places, None));
    let dx = layout.building()[0] - shop.building()[0];
    assert_eq!(dx, 2_000);
    let c = shop.court();
    assert_eq!(layout.court(), [c[0] + dx, c[1], c[2] + dx, c[3]]);
    assert_eq!((layout.dock_count(), layout.docks().count()), (0, 0));
    assert!(
        (layout.to_site(&f).anchors.iter()).all(|a| a.vehicle_class.as_deref() != Some("freight"))
    );
    placed(&rectangle(60_000, 60_000), &street_first(4), &f);
}

/// `PARCEL-105`: a factory whose own yard has one to four car places gets that many on its
/// generated plot, at most one shift's crew; with none, or five and more, a place a worker of the
/// shift. A truck's place and a loading bay are no car places, and a shop's asset keeps its crew's
/// places. The registered plot, its site's anchors (the places the workers park on) and
/// `staff_places_of` agree.
#[test]
fn a_factory_with_few_places_of_its_own_gets_them_in_one_row() {
    use crate::simulation::buildings::allocator::BuildingAllocator;
    use crate::simulation::economy::definitions::load_runtime_economy_catalog;
    use crate::simulation::parcels::plot::AssetPlots;
    let catalog = load_runtime_economy_catalog().unwrap();
    let place = |k: usize, class: &str| {
        format!(
            "\n[[anchors]]\ntype = \"parking\"\nname = \"place {k}\"\nposition = [{}, 0, 14]\n\
             forward = [0, 0, -1]\nwidth_m = 2.5\nlength_m = 5\n{class}",
            k as f32 * 2.5 - 12.0
        )
    };
    let car = "vehicle_class = \"car\"\n";
    // the factory registered with `own` car places, two trucks' places and a loading bay
    let entry = |own: usize, profile: &str| {
        let mut text: String = (0..own).map(|k| place(k, if k == 0 { "" } else { car })).collect();
        text += &place(7, "vehicle_class = \"freight\"\n");
        text += &place(8, "vehicle_class = \"service\"\n");
        text += "\n[[anchors]]\ntype = \"loading_bay\"\nname = \"dock\"\nposition = [23, 0, 0]\n\
                 forward = [-1, 0, 0]\nwidth_m = 3.5\nlength_m = 8\nvehicle_class = \"freight\"\n";
        let mut manifest = factory_manifest(&text);
        manifest.building.as_mut().unwrap().economy_profile = Some(profile.to_owned());
        registered(manifest)
    };
    // the machinery factory's shift has 6 workers, the bakery's 3
    let (six, three) = ("machinery_factory_basic", "bakery_small");
    for (own, profile, want, court) in [
        (0, six, 6, (2, 3)),
        (1, six, 1, (1, 1)),
        (4, six, 4, (1, 4)),
        (5, six, 6, (2, 3)),
        (0, three, 3, (1, 3)),
        (2, three, 2, (1, 2)),
        (4, three, 3, (1, 3)),
        (5, three, 3, (1, 3)),
    ] {
        let entry = entry(own, profile);
        assert_eq!(entry.manifest.car_places(), own as u32);
        assert_eq!(BuildingAllocator::staff_places_of(Some(&entry), &catalog), Some(want));
        let Some(Ok(AssetPlots::Industry(plot))) = entry.plots.as_ref().map(|p| p.as_deref()) else {
            panic!("{own} places, {profile}: a factory's plot")
        };
        let parked = (plot.site().anchors.iter())
            .filter(|a| a.anchor_type == AnchorType::Parking)
            .count();
        assert_eq!((plot.layout().places(), parked), (want as u8, want as usize));
        assert_eq!(plot.layout().court_size(), court, "{own} places, {profile}");
    }
    // a shop's asset with four places keeps a place a worker
    let mut shop = entry(4, six);
    shop.manifest.building.as_mut().unwrap().zone_type = Some(crate::assets::ZoneClass::Commercial);
    assert_eq!(BuildingAllocator::staff_places_of(Some(&shop), &catalog), Some(6));
}

#[test]
fn loading_doors_the_recipe_does_not_serve_are_refused() {
    let m = factory("machinery_factory_1").main;
    let check =
        |door: [i64; 2], doors| IndustryInputs::unchecked(m.box_lo, m.box_hi, door, 4, doors).1;
    let right = Some([8_000, 6_600]);
    assert_eq!(check(m.door, [None, None, right]), Ok(()));
    // behind the face it opens on
    let behind = Some([7_000, 6_600]);
    assert_eq!(
        check(m.door, [None, None, behind]),
        Err(IndustryRefusal::LoadingDoor)
    );
    let behind_left = Some([m.box_lo[0] + 1, 6_600]);
    assert_eq!(
        check(m.door, [None, behind_left, None]),
        Err(IndustryRefusal::LoadingDoor)
    );
    // a front door with a side door
    let front = Some([-20_000, m.box_lo[1]]);
    assert_eq!(
        check(m.door, [front, None, right]),
        Err(IndustryRefusal::LoadingDoor)
    );
    // the main door's walk would reach the apron: 601 mm from the right end is served, 599 not
    assert_eq!(check([7_384, m.door[1]], [None, None, right]), Ok(()));
    assert_eq!(
        check([7_385, m.door[1]], [None, None, right]),
        Err(IndustryRefusal::LoadingDoor)
    );
}

// A factory's manifest of one box 30 x 20 m, its main door on the front face and loading bays
// as given (`position`, `forward`), registered so its walls are made.
pub(in crate::simulation::parcels::plot) fn factory_entry(bays: &[([f32; 2], [f32; 2])]) -> crate::assets::AssetEntry {
    let mut text = String::new();
    for (k, (p, f)) in bays.iter().enumerate() {
        text += &format!(
            "\n[[anchors]]\ntype = \"loading_bay\"\nname = \"door {k}\"\nposition = [{}, 0, {}]\n\
             forward = [{}, 0, {}]\nwidth_m = 3.5\nlength_m = 8\nvehicle_class = \"freight\"\n",
            p[0], p[1], f[0], f[1]
        );
    }
    registered(factory_manifest(&text))
}

// `manifest` as the game registers it.
pub(crate) fn registered(manifest: AssetManifest) -> crate::assets::AssetEntry {
    let mut registry = AssetRegistry::new();
    registry.register("test", manifest, String::new());
    registry
        .get("test:factory_test")
        .expect("registered")
        .clone()
}

// The box's manifest with the anchors `loading` (TOML) after its main door.
fn factory_manifest(loading: &str) -> AssetManifest {
    let text = String::from(
        r#"asset_id = "factory_test"
display_name = "Factory"

[building]
placement_mode = "zoned_private"
zone_type = "industrial"
density = "low"
lot_width_cells = 5
lot_depth_cells = 4
frontage_forward = [0, 0, 1]
economy_profile = "machinery_factory_basic"

[[mesh_parts]]
name = "box.glb"
position = [0, 0, 0]

[[mesh_parts.lods]]
file = "box.glb"
distance_min_m = 0

[[anchors]]
type = "entrance"
name = "main"
position = [0, 0, 10]
forward = [0, 0, 1]
"#,
    ) + loading;
    let mut manifest: AssetManifest = text.parse().expect("a manifest");
    manifest.mesh_parts[0].imported_bounds = Some([[-15.0, 0.0, -10.0], [15.0, 8.0, 10.0]]);
    manifest
}

/// The box's outer wall with a recess 4 m wide and 6 m deep in its front face about `x = -9`.
pub(crate) const RECESSED: [[f32; 2]; 8] = [
    [-15.0, -10.0],
    [15.0, -10.0],
    [15.0, 10.0],
    [-7.0, 10.0],
    [-7.0, 4.0],
    [-11.0, 4.0],
    [-11.0, 10.0],
    [-15.0, 10.0],
];

/// The factory of one box with a stated loading door at `(-9, 4)`, 6 m behind its front face, and
/// the footprint `rings`: `test:factory_test` once registered.
pub(crate) fn recessed_manifest(rings: Vec<Vec<[f32; 2]>>) -> AssetManifest {
    let mut manifest = factory_manifest(
        "\n[[anchors]]\ntype = \"loading_door\"\nname = \"dock\"\nposition = [-9, 0, 4]\n\
         forward = [0, 0, 1]\nwidth_m = 2.6\n",
    );
    manifest.mesh_parts[0].footprint = rings;
    manifest
}

/// `PARCEL-93`: a front door in a clear recess has its bay against the door at every rung, own
/// gates and one gate, on the lot proof's geometry; and with the recess forced to 0 every form's
/// layout is the same in all but the bay.
#[test]
fn a_front_door_in_a_clear_recess_has_its_bay_at_the_door() {
    use super::super::court_ladder;
    let read = |rings| IndustryInputs::read(&registered(recessed_manifest(rings)), 6).unwrap();
    let f = read(vec![RECESSED.to_vec()]);
    // served from the point on the face, 6 m in less the clearance to the door's wall
    let recess = 6_000 - DOCK_WALL_CLEARANCE_MM;
    assert_eq!((f.main.dock, f.main.recess), (Some([-9_000, -10_000]), recess));
    let mut at_face = f.clone();
    at_face.main.recess = 0;
    let mut walks = [0, 0];
    for form in court_ladder(true).into_iter().flatten() {
        let [layout, before] =
            [&f, &at_face].map(|f| IndustryLayout::of_form(f, form).expect("one dock"));
        walks[usize::from(layout.joined())] += 1;
        assert_layout(&layout);
        let [dock, old] = [&layout, &before].map(|l| l.docks().next().expect("a dock"));
        let end = [-9_000, 4_000 + DOCK_WALL_CLEARANCE_MM];
        assert_eq!(layout.local_mm(dock.door), end, "{form:?}: at the door");
        assert_eq!(dock.bay[3], dock.door[1], "{form:?}");
        let moved = |[a, b]: [i64; 2]| [a, b + recess];
        let [a0, b0, a1, b1] = old.bay;
        let want = IndustryDock {
            door: moved(old.door),
            bay: [a0, b0 + recess, a1, b1 + recess],
            entry: moved(old.entry),
            aisle_point: moved(old.aisle_point),
            ..old
        };
        assert_eq!(dock, want, "{form:?}: the bay and its way's end alone");
        assert_eq!((layout.need(), layout.yard()), (before.need(), before.yard()));
        let [mut site, mut was] = [layout.to_site(&f), before.to_site(&at_face)];
        let [bay, bay_was] = [&mut site, &mut was].map(|s| s.anchors.pop().expect("the bay"));
        assert_eq!(bay.anchor_type, AnchorType::LoadingBay);
        assert!((bay_was.position[2] - bay.position[2] - 5.95).abs() < 1e-5, "{form:?}");
        assert_eq!(format!("{site:?}"), format!("{was:?}"), "{form:?}: the rest of the site");
    }
    assert!(walks[0] > 0 && walks[1] > 0, "{walks:?}");
    placed(&rectangle(60_000, 60_000), &street_first(4), &f);
}

/// `PARCEL-93`: what the truck's bay cannot go into stays served at the face, the layout and the
/// site as before to the bit: a wall edge in the bay's strip, a wall round the whole strip that
/// has no edge in it, no footprint; an edge beside the bay's 3.5 m does not hold it back. A side
/// door in a recess is served at its face.
#[test]
fn a_front_door_behind_a_wall_is_served_at_the_face() {
    let rect = |x0: f32, z0: f32, x1: f32, z1: f32| vec![[x0, z0], [x1, z0], [x1, z1], [x0, z1]];
    let read = |rings| IndustryInputs::read(&registered(recessed_manifest(rings)), 6).unwrap();
    let open = read(vec![RECESSED.to_vec()]);
    let mut at_face = open.clone();
    at_face.main.recess = 0;
    let before = IndustryLayout::make(&at_face);
    for (name, rings) in [
        ("a step in the bay", vec![RECESSED.to_vec(), rect(-7.5, 6.0, -7.0, 7.0)]),
        ("a wall round it all", vec![rect(-15.0, -10.0, 15.0, 10.0)]),
        ("no footprint", vec![]),
    ] {
        let f = read(rings);
        assert_eq!(f.main.recess, 0, "{name}");
        let layout = IndustryLayout::make(&f);
        assert_eq!(layout, before, "{name}");
        let [site, was] = [layout.to_site(&f), before.to_site(&at_face)];
        assert_eq!(format!("{site:?}"), format!("{was:?}"), "{name}");
    }
    let beside = read(vec![RECESSED.to_vec(), rect(-7.2, 6.0, -7.0, 7.0)]);
    assert_eq!(beside.main.recess, 6_000 - DOCK_WALL_CLEARANCE_MM, "a step beside the bay");
    // a door no further behind the face than the clearance keeps its bay at the face
    for (z, recess) in [(9.95, 0), (9.94, 10)] {
        let mut manifest = recessed_manifest(vec![vec![
            [-15.0, -10.0], [15.0, -10.0], [15.0, 10.0], [-7.0, 10.0],
            [-7.0, z], [-11.0, z], [-11.0, 10.0], [-15.0, 10.0],
        ]]);
        let door = (manifest.anchors.iter_mut()).find(|a| a.anchor_type == AnchorType::LoadingDoor);
        door.expect("the door").position[2] = z;
        let f = IndustryInputs::read(&registered(manifest), 6).unwrap();
        assert_eq!(f.main.recess, recess, "a door at {z}");
    }
    let mut side = factory_manifest(
        "\n[[anchors]]\ntype = \"loading_door\"\nname = \"dock\"\nposition = [14.6, 0, 0]\n\
         forward = [1, 0, 0]\nwidth_m = 2.6\n",
    );
    side.mesh_parts[0].footprint = vec![rect(-15.0, -10.0, 14.6, 10.0)];
    let f = IndustryInputs::read(&registered(side), 6).unwrap();
    assert_eq!((f.sides, f.main.recess), ([None, Some([15_000, 0])], 0));
}

#[test]
fn a_loading_doors_face_is_read_and_a_back_face_door_is_refused() {
    // a bay reaching from 8 m out to the right face: the door at its far end, facing out
    let right = factory_entry(&[([23.0, 0.0], [-1.0, 0.0])]);
    let f = IndustryInputs::read(&right, 4).expect("served");
    assert_eq!(f.sides, [None, Some([15_000, 0])]);
    let left = factory_entry(&[([-23.0, 2.0], [1.0, 0.0])]);
    assert_eq!(
        IndustryInputs::read(&left, 4).expect("served").sides,
        [Some([-15_000, -2_000]), None]
    );
    let both = factory_entry(&[([23.0, 0.0], [-1.0, 0.0]), ([-23.0, 0.0], [1.0, 0.0])]);
    assert_eq!(IndustryInputs::read(&both, 4).expect("served").docks(), 2);
    let front = factory_entry(&[([-8.0, 18.0], [0.0, -1.0])]);
    assert_eq!(
        IndustryInputs::read(&front, 4).expect("served").main.dock,
        Some([-8_000, -10_000])
    );
    // the back face: a truck would need a lane round the building
    let back = factory_entry(&[([0.0, -18.0], [0.0, 1.0])]);
    assert_eq!(
        IndustryInputs::read(&back, 4).err(),
        Some(IndustryRefusal::BackDoor)
    );
    let two_right = factory_entry(&[([23.0, 0.0], [-1.0, 0.0]), ([23.0, 5.0], [-1.0, 0.0])]);
    assert_eq!(
        IndustryInputs::read(&two_right, 4).err(),
        Some(IndustryRefusal::LoadingDoor)
    );
    assert_eq!(
        IndustryInputs::read(&right, 0).err(),
        Some(IndustryRefusal::Workers)
    );
}

// The block point of `R`'s point `[a, b]`, millimetres (`a` runs against the frame's `t`,
// section 18.1), as `f64`.
fn block_point(land: &IndustryOnLand, [a, b]: [i64; 2]) -> [f64; 2] {
    let (rect, need) = (land.placed.rect, land.layout.need());
    let (num, den) = rect.centre();
    let (ux, uz) = (rect.dir[0] as f64, rect.dir[1] as f64);
    let l = ux.hypot(uz);
    let (ux, uz) = (ux / l, uz / l);
    let a = need.width as f64 / 2.0 - a as f64;
    let b = b as f64 - need.depth as f64 / 2.0;
    [
        num[0] as f64 / den as f64 + a * ux - b * uz,
        num[1] as f64 / den as f64 + a * uz + b * ux,
    ]
}

#[test]
fn a_corner_parcel_puts_the_gate_where_the_door_puts_it() {
    // the side street along x = 0, a 6 m curb return, the front street along y = 0; R is found
    // first along the side street, centred in its 64 m run
    let polygon: Vec<Point> = vec![
        [0, 6_000],
        [6_000, 0],
        [80_000, 0],
        [80_000, 70_000],
        [0, 70_000],
    ];
    let front = vec![true, true, false, false, true];
    let machinery = factory("machinery_factory_1");
    let mut gates = Vec::new();
    for f in [machinery.clone(), mirror(&machinery)] {
        let land = placed(&polygon, &front, &f);
        assert_eq!(land.placed.rect.dir, [0, -64_000]);
        let dock = land.layout.docks().next().expect("a dock");
        let [x, y] = block_point(&land, dock.gate);
        assert!(x.abs() < 1e-6, "the gate on the side street's line: {x}");
        gates.push((dock.face, y));
    }
    // R centred in its 8.541 m of room (round P13n: 2 m wider, the apron on the box's far
    // side). The right side yard's gate stands 10.4955 m from the run's far end, away from the
    // junction; the left side yard's (the mirror) 16.4955 m from the front street's curb line,
    // its 4.5 m kerb cut ending 8.2455 m past the curb return. On a corner just large enough (no
    // room) the cut would end 3.975 m past `R`'s side: 2 m of margin, the yard's 4.225 m beyond
    // the gate's line, less half the cut.
    assert_eq!(gates[0].0, DockFace::Right);
    assert!((gates[0].1 - 59_504.5).abs() < 0.01, "{gates:?}");
    assert_eq!(gates[1].0, DockFace::Left);
    assert!((gates[1].1 - 16_495.5).abs() < 0.01, "{gates:?}");
}

#[test]
fn a_joined_plot_holds_the_food_factory_no_single_parcel_holds() {
    let food = factory("food_processing_factory_1");
    assert_eq!(
        on(&rectangle(40_000, 60_000), &street_first(4), &food),
        Err(IndustryRefusal::NoFit)
    );
    // two such parcels joined (section 10.1): one polygon, the same steps
    let joined: Vec<Point> = vec![
        [0, 0],
        [40_000, 0],
        [80_000, 0],
        [80_000, 60_000],
        [40_000, 60_000],
        [0, 60_000],
    ];
    let mut front = vec![false; joined.len()];
    front[..2].fill(true);
    let land = placed(&joined, &front, &food);
    assert_eq!(land.placed.rect.along, (80_000 - 65_175) * 80_000 / 2);
}

#[test]
fn a_much_larger_parcel_takes_r_centred_in_its_room() {
    let land = placed(
        &rectangle(150_000, 120_000),
        &street_first(4),
        &factory("machinery_factory_1"),
    );
    assert_eq!(land.placed.rect.along, (150_000 - 55_459) * 150_000 / 2);
}

#[test]
fn just_large_enough_and_one_millimetre_less() {
    for (i, row) in PACK.iter().enumerate() {
        let f = pack_factory(i);
        let need = IndustryLayout::make(&f).need();
        let (w, d) = (need.width, need.depth);
        let land = placed(&rectangle(w, d), &street_first(4), &f);
        assert_eq!(land.placed.rect.along, 0);
        // the paving and the building 2 m from either side line, at it on both
        let layout = land.layout;
        let mut rects = Vec::new();
        layout.surfaces(&mut rects);
        let lo = (rects.iter().map(|s| s.rect[0]))
            .chain([layout.building()[0]])
            .min();
        let hi = (rects.iter().map(|s| s.rect[2]))
            .chain([layout.building()[2]])
            .max();
        assert_eq!((lo, hi), (Some(2_000), Some(w - 2_000)), "{}", row.0);
        for (w, d) in [(w - 1, d), (w, d - 1)] {
            assert_eq!(
                on(&rectangle(w, d), &street_first(4), &f),
                Err(IndustryRefusal::NoFit)
            );
        }
    }
}

/// Round P13t: every form of every pack factory is laid within `R`, its paving apart and 2 m
/// inside `R` on the pad, every place and the dock proven by the lot proof's geometry (with one
/// gate, each place by its own route through the dock's lane); each ladder's rungs are as wide as
/// the first and no shallower than the rung before; every form's byte gives its layout again.
#[test]
fn every_form_of_every_factory_is_laid_and_proven() {
    use super::super::{DriveSide, PlotForm, court_ladder};
    for i in 0..PACK.len() {
        let f = pack_factory(i);
        let first = IndustryLayout::make(&f);
        assert_eq!(IndustryLayout::of_form(&f, PlotForm::of_side(DriveSide::Right)), Some(first));
        for byte in 0..=u8::MAX {
            let form = PlotForm::from_byte(byte);
            let Some(layout) = form.and_then(|form| IndustryLayout::of_form(&f, form)) else {
                assert!(IndustryLayout::from_saved(byte, &f).is_err(), "{i} {byte}");
                continue;
            };
            assert_eq!(IndustryLayout::from_saved(byte, &f), Ok(layout));
            assert_layout(&layout);
            assert_eq!(layout.joined(), byte & 2 != 0, "{i} {byte}");
            assert_eq!(layout.need().width, first.need().width, "{i} {byte}: no wider");
        }
        let mut depth = 0;
        for form in court_ladder(first.dock_count() == 1).into_iter().flatten() {
            let need = IndustryLayout::of_form(&f, form).unwrap().need();
            assert!(need.depth >= depth, "{i} {form:?}");
            depth = need.depth;
        }
    }
}

#[test]
fn the_layout_is_made_again_from_its_saved_form_to_the_bit() {
    for i in 0..PACK.len() {
        let f = pack_factory(i);
        let layout = IndustryLayout::make(&f);
        assert_eq!(layout.saved(), 0);
        assert_eq!(IndustryLayout::from_saved(layout.saved(), &f), Ok(layout));
        assert_eq!(
            IndustryLayout::from_saved(1, &f),
            Err(super::super::Refusal::BadSaved)
        );
    }
    assert_eq!(std::mem::size_of::<IndustryLayout>(), 92);
    let land = placed(
        &rectangle(70_000, 60_000),
        &street_first(4),
        &factory("food_processing_factory_1"),
    );
    let need = land.layout.need();
    assert_eq!(land.placed.saved.rect(&need), land.placed.rect);
    assert_eq!(land.placed.saved.pose(&need), land.placed.pose);
}

#[test]
fn the_same_inputs_give_the_same_bytes() {
    let (polygon, front) = (rectangle(71_000, 62_000), street_first(4));
    for i in 0..PACK.len() {
        let (a, b) = (
            on(&polygon, &front, &pack_factory(i)),
            on(&polygon, &front, &pack_factory(i)),
        );
        assert_eq!(a, b);
        let (sa, sb) = (
            a.unwrap().layout.to_site(&pack_factory(i)),
            b.unwrap().layout.to_site(&pack_factory(i)),
        );
        assert_eq!(format!("{sa:?}"), format!("{sb:?}"));
    }
}

#[test]
fn to_site_gives_the_layout_in_the_manifests_types_inside_its_lot() {
    for (i, row) in PACK.iter().enumerate() {
        let f = pack_factory(i);
        let layout = IndustryLayout::make(&f);
        let site = layout.to_site(&f);
        let [lo, hi] = site.lot;
        let need = layout.need();
        assert_eq!(((hi[0] - lo[0]) * 1000.0).round() as i64, need.width);
        assert_eq!(((hi[1] - lo[1]) * 1000.0).round() as i64, need.depth);
        let inside = |p: [f32; 2]| {
            p[0] >= lo[0] - 1e-3
                && p[0] <= hi[0] + 1e-3
                && p[1] >= lo[1] - 1e-3
                && p[1] <= hi[1] + 1e-3
        };
        // the entrance, the car Driveways, the gate, the places, the bay
        let aisles = usize::from(layout.aisles());
        let mut types = vec![AnchorType::Entrance];
        types.extend(std::iter::repeat_n(AnchorType::Driveway, aisles + 1));
        types.extend(std::iter::repeat_n(AnchorType::Parking, usize::from(row.4)));
        types.push(AnchorType::LoadingBay);
        let got: Vec<AnchorType> = site.anchors.iter().map(|a| a.anchor_type).collect();
        assert_eq!(got, types, "{}", row.0);
        assert_eq!(
            format!("{:?}", site.anchors[0]),
            format!("{:?}", f.main.entrance)
        );
        for a in &site.anchors[1..] {
            assert!(inside([a.position[0], a.position[2]]), "{}", row.0);
            let fw = a.forward;
            assert_eq!(fw[0].abs() + fw[2].abs(), 1.0);
            match a.anchor_type {
                AnchorType::Driveway => {
                    assert_eq!(fw, [0.0, 0.0, -1.0]);
                    let freight = a.vehicle_class.as_deref() == Some("freight");
                    assert_eq!(a.width_m, Some(if freight { 4.5 } else { 6.0 }));
                    assert_eq!(a.name, if freight { "gate" } else { "aisle" });
                }
                AnchorType::Parking => {
                    assert_eq!((a.width_m, a.length_m), (Some(2.5), Some(5.0)));
                    assert_eq!(fw[2], 0.0, "square to the aisle");
                }
                AnchorType::LoadingBay => {
                    assert_eq!((a.width_m, a.length_m), (Some(3.5), Some(8.0)));
                    assert_eq!(a.stand, Some(BayStand::TailIn));
                    assert!(a.route_in.is_empty() && a.route_out.is_empty() && a.exit.is_none());
                    // square to the side face; its far end the loading door as the asset states it
                    assert_eq!(fw[2], 0.0);
                    let far = [a.position[0] + fw[0] * 8.0, a.position[2] + fw[2] * 8.0];
                    let [da, db] = row.5.iter().flatten().next().expect("a loading door");
                    assert!((far[0] - *da as f32 / 1000.0).abs() < 1e-4, "{far:?}");
                    assert!((far[1] + *db as f32 / 1000.0).abs() < 1e-4, "{far:?}");
                }
                _ => unreachable!(),
            }
        }
        for sf in &site.surfaces {
            assert!(sf.vertices.iter().all(|&p| inside(p)));
        }
        let door = layout.local_m(layout.door());
        let way = site.door_way.as_ref().expect("a door way");
        assert_eq!(way[0], door);
        assert_eq!(site.stop_ways.len(), usize::from(row.4));
        for (k, (index, way)) in site.stop_ways.iter().enumerate() {
            assert_eq!(*index as usize, 2 + aisles + k);
            assert_eq!(
                site.anchors[*index as usize].anchor_type,
                AnchorType::Parking
            );
            assert_eq!(*way.last().unwrap(), door);
            assert!(way.iter().all(|&p| inside(p)));
        }
    }
}

#[test]
fn a_factorys_border_is_the_house_recipes() {
    let (polygon, front) = (rectangle(60_000, 50_000), street_first(4));
    let mut out = Vec::new();
    border_stretches(
        &polygon,
        &front,
        1,
        &[],
        &mut BorderScratch::default(),
        &mut out,
    );
    assert_eq!(out.len(), 4);
    assert_eq!(
        (out[0].from, out[0].to, out[0].street),
        ([0, 750], [60_000, 750], true)
    );
}

// The least strip of ground kept between two paved pieces: the land beyond every yard (the pad's
// tie-in inset), in which the border's hedge stands.
const GROUND_STRIP_MM: i64 = 2_000;

// The length two rectangles share: their common edge's, `i64::MAX` when they overlap, 0 when they
// meet at a corner or not at all.
fn shared(r: [i64; 4], s: [i64; 4]) -> i64 {
    let common = |k: usize| r[k + 2].min(s[k + 2]) - r[k].max(s[k]);
    match (common(0), common(1)) {
        (a, b) if a > 0 && b > 0 => i64::MAX,
        (0, b) if b > 0 => b,
        (a, 0) if a > 0 => a,
        _ => 0,
    }
}

// The number of connected parts of `paving`: two rectangles are joined when they share an edge
// of positive length or overlap; a touching corner joins nothing. Union-find, O(n^2).
fn paving_parts(paving: &[[i64; 4]]) -> usize {
    let mut root: Vec<usize> = (0..paving.len()).collect();
    fn find(root: &mut [usize], mut i: usize) -> usize {
        while root[i] != i {
            root[i] = root[root[i]];
            i = root[i];
        }
        i
    }
    for i in 0..paving.len() {
        for j in i + 1..paving.len() {
            if shared(paving[i], paving[j]) > 0 {
                let (a, b) = (find(&mut root, i), find(&mut root, j));
                root[a] = b;
            }
        }
    }
    (0..paving.len()).filter(|&i| find(&mut root, i) == i).count()
}

// A strip of ground narrower than `GROUND_STRIP_MM` between two paved pieces facing each other
// (their extents across overlapping), not all paved by others: the first found, else `None`.
fn narrow_ground(paving: &[[i64; 4]]) -> Option<([i64; 4], [i64; 4])> {
    for &r in paving {
        for &s in paving {
            for k in 0..2 {
                let o = 1 - k;
                let (c0, c1) = (r[o].max(s[o]), r[o + 2].min(s[o + 2]));
                let gap = s[k] - r[k + 2];
                if c1 <= c0 || gap <= 0 || gap >= GROUND_STRIP_MM {
                    continue;
                }
                let mut strip = [0; 4];
                (strip[k], strip[k + 2], strip[o], strip[o + 2]) = (r[k + 2], s[k], c0, c1);
                if !covered(strip, paving) {
                    return Some((r, s));
                }
            }
        }
    }
    None
}

/// The user's rule (2026-12-09, 21.4 "Industry", the yard): a factory's paving is one connected
/// area that reaches the street at its gates, and no strip of ground narrower than the hedge's
/// strip lies between two paved pieces; for every form of both pack factories (every rung of the
/// slope ladder) and their mirrors.
#[test]
fn every_form_of_every_factory_is_paved_as_one_area() {
    for (i, row) in PACK.iter().enumerate() {
        for f in [pack_factory(i), mirror(&pack_factory(i))] {
            for byte in 0..=u8::MAX {
                let form = super::super::PlotForm::from_byte(byte);
                let Some(layout) = form.and_then(|form| IndustryLayout::of_form(&f, form)) else {
                    continue;
                };
                let mut rects = Vec::new();
                layout.surfaces(&mut rects);
                let paving: Vec<[i64; 4]> = rects.iter().map(|s| s.rect).collect();
                let name = format!("{} byte {byte}", row.0);
                assert_eq!(paving_parts(&paving), 1, "{name}: one paved area");
                assert_eq!(narrow_ground(&paving), None, "{name}: a narrow strip of ground");
                for dock in layout.docks() {
                    let gate = [dock.gate[0] - 1, 0, dock.gate[0] + 1, 1];
                    assert!(covered(gate, &paving), "{name}: the paving at the gate");
                }
            }
        }
    }
}

// The pad's convex hull area, mm2: the building box and every surface on the pad (18.3's rule),
// by the monotone chain in integers.
fn pad_area(layout: &IndustryLayout, rects: &[super::super::shops::ShopSurface]) -> i128 {
    let mut points: Vec<[i64; 2]> = corners(layout.building()).to_vec();
    for s in rects.iter().filter(|s| !s.setback) {
        points.extend(corners(s.rect));
    }
    points.sort_unstable();
    points.dedup();
    let cross = |o: [i64; 2], a: [i64; 2], b: [i64; 2]| {
        i128::from(a[0] - o[0]) * i128::from(b[1] - o[1])
            - i128::from(a[1] - o[1]) * i128::from(b[0] - o[0])
    };
    let chain = |points: &mut dyn Iterator<Item = [i64; 2]>| {
        let mut half: Vec<[i64; 2]> = Vec::new();
        for p in points {
            while half.len() >= 2 && cross(half[half.len() - 2], half[half.len() - 1], p) <= 0 {
                half.pop();
            }
            half.push(p);
        }
        half.pop();
        half
    };
    let mut hull = chain(&mut points.iter().copied());
    hull.extend(chain(&mut points.iter().rev().copied()));
    let n = hull.len();
    (0..n)
        .map(|k| {
            let (p, q) = (hull[k], hull[(k + 1) % n]);
            i128::from(p[0]) * i128::from(q[1]) - i128::from(q[0]) * i128::from(p[1])
        })
        .sum::<i128>()
        .abs()
        / 2
}

/// The record of round P13n: for every form of both pack factories, `R`, the paved area outside
/// the building box and under it, the green (unpaved) area of `R` outside the box, the pad's
/// extent and its hull's area, and the number of paved parts, m2 to the cm2.
///
/// `$TEST_BINARY simulation::parcels::plot::industry::tests::factory_yard_record --exact --ignored --nocapture`
#[test]
#[ignore = "PARCEL-13 P13n record of the factories' yards"]
fn factory_yard_record() {
    let m2 = |a: i128| a as f64 / 1e6;
    for (i, row) in PACK.iter().enumerate() {
        let f = pack_factory(i);
        for byte in 0..=u8::MAX {
            let form = super::super::PlotForm::from_byte(byte);
            let Some(layout) = form.and_then(|form| IndustryLayout::of_form(&f, form)) else {
                continue;
            };
            let mut rects = Vec::new();
            layout.surfaces(&mut rects);
            let need = layout.need();
            let k = layout.building();
            let area = |r: [i64; 4]| i128::from(r[2] - r[0]) * i128::from(r[3] - r[1]);
            let under = |r: [i64; 4]| {
                let c = [r[0].max(k[0]), r[1].max(k[1]), r[2].min(k[2]), r[3].min(k[3])];
                if c[0] < c[2] && c[1] < c[3] { area(c) } else { 0 }
            };
            let paved: i128 = rects.iter().map(|s| area(s.rect)).sum();
            let paved_under: i128 = rects.iter().map(|s| under(s.rect)).sum();
            let lot = i128::from(need.width) * i128::from(need.depth);
            let green = lot - area(k) - (paved - paved_under);
            let paving: Vec<[i64; 4]> = rects.iter().map(|s| s.rect).collect();
            eprintln!(
                "P13N_YARD {} byte {byte} {:?}: R {}x{} paved {:.2} under the box {:.2} green \
                 {:.2} pad {:?} hull {:.2} parts {} surfaces {}",
                row.0,
                form.map(|f| (f.walk(), f.step())),
                need.width,
                need.depth,
                m2(paved - paved_under),
                m2(paved_under),
                m2(green),
                super::price::generated_pad(&layout),
                m2(pad_area(&layout, &rects)),
                paving_parts(&paving),
                rects.len(),
            );
        }
    }
}
