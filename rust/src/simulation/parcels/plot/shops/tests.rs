// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the shop recipe (`docs/parcels.md` section 21.4) by coordinates: every shop of the
//! Kuopio pack on a plain parcel (the inputs as the pack gives them, [`PACK`], checked against
//! the pack itself by the ignored price list), with and without a loading door, the court on
//! either side of the lane, a corner, a joined plot, a much larger parcel, just large enough and
//! one millimetre less, the layout made again from its saved form, the border, determinism, and
//! every placed layout through the lot proof's geometry as it would read it.

use super::super::border::{BorderScratch, border_stretches};
use super::layout::SETBACK_RUN_MM;
use super::*;
use crate::assets::AnchorType;
use crate::assets::asset::BayStand;
use crate::assets::asset::validation::SETBACK_MIN_RUN_M;
use crate::simulation::parcels::place::tests::check_site;
use crate::simulation::parcels::types::Point;
use crate::simulation::parking::validation::ProofClass;

// id, box low corner, box high corner, door, places, loading door
pub(in crate::simulation::parcels::plot) type PackRow = (
    &'static str,
    [i64; 2],
    [i64; 2],
    [i64; 2],
    u8,
    Option<[i64; 2]>,
);

/// The Kuopio pack's shops (0.3.1, read on 2026-12-08): id, building box `[A0, B0]`, `[A1, B1]`,
/// the main door, the places (the economy profile's workers) and the loading door, in the need's
/// frame from the asset's origin, millimetres. Every one fronts `+Z` and its door opens on the
/// front face.
pub(in crate::simulation::parcels::plot) const PACK: [PackRow; 5] = [
    (
        "barber_1",
        [-5454, 516],
        [5454, 10001],
        [-3465, 1367],
        4,
        None,
    ),
    (
        "grocery_store_1",
        [-15750, 2000],
        [19250, 23181],
        [15500, 5750],
        15,
        Some([-10750, 1990]),
    ),
    (
        "hair_salon_1",
        [-5063, -400],
        [5063, 10000],
        [1750, 500],
        4,
        None,
    ),
    (
        "kiosk_1",
        [-3375, -350],
        [3375, 5000],
        [-2275, 1250],
        2,
        None,
    ),
    (
        "pharmacy_1",
        [-13080, -1340],
        [12900, 17140],
        [0, -100],
        6,
        Some([-4900, -1400]),
    ),
];

pub(in crate::simulation::parcels::plot) fn pack_shop(i: usize) -> ShopInputs {
    let (_, lo, hi, door, places, dock) = PACK[i];
    ShopInputs::of(lo, hi, door, places, dock)
}

fn shop(name: &str) -> ShopInputs {
    pack_shop(PACK.iter().position(|row| row.0 == name).expect("a shop"))
}

/// The recipe rectangle `W x D` of each shop of [`PACK`], by name: what the landing cut's record
/// reads (`docs/parcels.md` section 20.28).
pub(crate) fn pack_needs() -> Vec<(&'static str, i64, i64)> {
    (0..PACK.len())
        .map(|i| {
            let need = ShopLayout::make(&pack_shop(i)).need();
            (PACK[i].0, need.width, need.depth)
        })
        .collect()
}

/// The pack's shops as read from the pack equal [`PACK`].
pub(super) fn assert_pack_table(shops: &[super::price::PackShop]) {
    assert_eq!(shops.len(), PACK.len());
    for (s, row) in shops.iter().zip(PACK) {
        assert!(s.id.ends_with(&format!(".{}", row.0)), "{} {}", s.id, row.0);
        let i = &s.inputs;
        assert_eq!(
            (i.front, i.box_lo, i.box_hi, i.door, i.places, i.dock),
            ([0, 1], row.1, row.2, row.3, row.4, row.5),
            "{}",
            s.id
        );
    }
}

/// Every point of a layout's site in asset-local millimetres: the surfaces' corners, the
/// Driveways, each place's and the bay's corners, the door way and the stop ways.
pub(super) fn layout_points(layout: &ShopLayout) -> Vec<[i64; 2]> {
    frame_points(layout)
        .iter()
        .map(|&p| layout.local_mm(p))
        .collect()
}

fn corners(r: [i64; 4]) -> [[i64; 2]; 4] {
    [[r[0], r[1]], [r[2], r[1]], [r[2], r[3]], [r[0], r[3]]]
}

// The same points in R's frame.
fn frame_points(layout: &ShopLayout) -> Vec<[i64; 2]> {
    let mut rects = Vec::new();
    layout.surfaces(&mut rects);
    layout.recess(&[], &mut rects);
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
    if let Some(bay) = bay_rect(layout) {
        points.extend(corners(bay));
    }
    points.extend(layout.door_way());
    points
}

// The loading bay's rectangle, when docked.
fn bay_rect(layout: &ShopLayout) -> Option<[i64; 4]> {
    let [a, b] = layout.bay_anchor()?;
    Some([
        a - BAY_WIDTH_MM / 2,
        b,
        a + BAY_WIDTH_MM / 2,
        b + BAY_LENGTH_MM,
    ])
}

pub(in crate::simulation::parcels::plot) fn rectangle(w: i64, d: i64) -> Vec<Point> {
    vec![[0, 0], [w, 0], [w, d], [0, d]]
}

pub(in crate::simulation::parcels::plot) fn street_first(n: usize) -> Vec<bool> {
    let mut front = vec![false; n];
    front[0] = true;
    front
}

pub(in crate::simulation::parcels::plot) fn plot<'a>(
    polygon: &'a [Point],
    front: &'a [bool],
) -> Plot<'a> {
    Plot {
        origin: [1_000_000, 2_000_000],
        polygon,
        front,
    }
}

pub(in crate::simulation::parcels::plot) fn on(polygon: &[Point], front: &[bool], shop: &ShopInputs) -> Result<ShopOnLand, ShopRefusal> {
    plot_shop_on(&plot(polygon, front), shop, &mut RectScratch::default())
}

// Open overlap of two rectangles: touching edges do not overlap.
pub(in crate::simulation::parcels::plot) fn overlaps(r: [i64; 4], s: [i64; 4]) -> bool {
    r[0] < s[2] && s[0] < r[2] && r[1] < s[3] && s[1] < r[3]
}

// Whether `r` is covered by the union of `paving`, exactly: every cell of the grid made by the
// rectangles' edges inside `r` lies in some paving rectangle (tested at its middle, doubled to
// stay whole).
pub(in crate::simulation::parcels::plot) fn covered(r: [i64; 4], paving: &[[i64; 4]]) -> bool {
    let cuts = |lo: i64, hi: i64, c: usize| {
        let mut v: Vec<i64> = (paving.iter())
            .flat_map(|p| [p[c], p[c + 2]])
            .filter(|&x| x > lo && x < hi)
            .chain([lo, hi])
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    };
    let (xs, ys) = (cuts(r[0], r[2], 0), cuts(r[1], r[3], 1));
    xs.windows(2).all(|x| {
        ys.windows(2).all(|y| {
            let (mx, my) = (x[0] + x[1], y[0] + y[1]);
            paving
                .iter()
                .any(|p| 2 * p[0] <= mx && mx <= 2 * p[2] && 2 * p[1] <= my && my <= 2 * p[3])
        })
    })
}

// The bounding box, outward to the millimetre, of a corridor of `width` along the leg `p q`
// reaching `reach` past both ends (the lot proof's swept body): a box holding the true corridor.
pub(in crate::simulation::parcels::plot) fn corridor(
    p: [i64; 2],
    q: [i64; 2],
    width: f64,
    reach: f64,
) -> [i64; 4] {
    let (dx, dy) = ((q[0] - p[0]) as f64, (q[1] - p[1]) as f64);
    let len = dx.hypot(dy);
    let (ux, uy) = (dx / len, dy / len);
    let (cx, cy) = ((p[0] + q[0]) as f64 / 2.0, (p[1] + q[1]) as f64 / 2.0);
    let (hl, hw) = (len / 2.0 + reach, width / 2.0);
    let (ex, ey) = (ux.abs() * hl + uy.abs() * hw, uy.abs() * hl + ux.abs() * hw);
    [
        (cx - ex).floor() as i64,
        (cy - ey).floor() as i64,
        (cx + ex).ceil() as i64,
        (cy + ey).ceil() as i64,
    ]
}

pub(in crate::simulation::parcels::plot) fn square(c: [i64; 2], side: f64) -> [i64; 4] {
    let h = side / 2.0;
    [
        (c[0] as f64 - h).floor() as i64,
        (c[1] as f64 - h).floor() as i64,
        (c[0] as f64 + h).ceil() as i64,
        (c[1] as f64 + h).ceil() as i64,
    ]
}

// The lot proof's stage A as `validate_bay` reads it (`parking/validation.rs`), on the layout in
// R's frame, for every place through its aisle's Driveway and for the dock through its gate: the
// bay at least the class's least bay and on paving; each leg's corridor (the body's width, the
// leg plus a body length) on paving, clear of the building box and of every other bay (for the
// truck, of every place); the car's turning square at its approach always and at a bend over 30
// degrees; the truck's way one straight line. Shapes leaving `R` on the street side (the gate's
// leg over the verge) are clipped to `b >= 0`. The box is the model's whole box, stricter than
// the walls the proof reads, less the recess a bay stands in (`PARCEL-87`).
pub(super) fn assert_proof_geometry(layout: &ShopLayout) {
    let mut rects = Vec::new();
    layout.surfaces(&mut rects);
    layout.recess(&[], &mut rects);
    let paving: Vec<[i64; 4]> = rects.iter().map(|s| s.rect).collect();
    let building = layout.building();
    let structure: Vec<[i64; 4]> = match bay_rect(layout) {
        Some([b0, _, b1, end]) if end > building[1] => {
            let [x0, y0, x1, y1] = building;
            vec![[x0, y0, b0, y1], [b1, y0, x1, y1], [b0, end, b1, y1]]
        }
        _ => vec![building],
    };
    let places: Vec<[i64; 4]> = (0..layout.places()).map(|i| layout.place(i).0).collect();
    let clip = |r: [i64; 4]| [r[0], r[1].max(0), r[2], r[3]];
    let clear = |r: [i64; 4], own: Option<usize>, what: &str| {
        let r = clip(r);
        assert!(covered(r, &paving), "{what} {r:?} leaves the paving");
        for wall in &structure {
            assert!(!overlaps(r, *wall), "{what} {r:?} meets the building");
        }
        for (k, p) in places.iter().enumerate() {
            assert!(
                Some(k) == own || !overlaps(r, *p),
                "{what} {r:?} meets place {k}"
            );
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
        clear(square(approach, env), None, "the approach's square");
        clear(
            corridor([at[0], -1], approach, cw, cr),
            None,
            "the gate's leg",
        );
    }
    for i in 0..layout.places() {
        let (r, g) = layout.place(i);
        let (anchor, sign) = layout.place_anchor(i);
        let k = usize::from(i);
        // along a: the place's length; across: its width
        assert!((r[2] - r[0]) as f32 >= car.min_bay[1] * 1000.0, "place {i}");
        assert!((r[3] - r[1]) as f32 >= car.min_bay[0] * 1000.0, "place {i}");
        clear(r, Some(k), "a place");
        let half = (r[2] - r[0]) / 2;
        let centre = [anchor[0] + sign * half, anchor[1]];
        // one gate (round P13t): the place's own route from the lane's gate, every leg's
        // corridor and the square at every bend on paving and clear
        if let Some(route) = layout.route_in(i) {
            let gate = layout.lane().map(|l| (l[0] + l[2]) / 2).expect("one gate is a lane's");
            let points = [[[gate, -1]].as_slice(), &route, &[centre]].concat();
            for leg in points.windows(2) {
                clear(corridor(leg[0], leg[1], cw, cr), Some(k), "a leg of the own route");
            }
            for &bend in &route {
                clear(square(bend, env), Some(k), "a bend of the own route");
            }
            continue;
        }
        let aisle_point = [anchor[0] - sign * lead, anchor[1]];
        let approach = [layout.driveway(g).0[0], lead];
        clear(
            corridor(approach, aisle_point, cw, cr),
            Some(k),
            "the way to the place's front",
        );
        clear(
            corridor(aisle_point, centre, cw, cr),
            Some(k),
            "the way into the place",
        );
        // the bend at the aisle point: from the approach's heading to the place's
        let (h0, h1) = (
            [
                (aisle_point[0] - approach[0]) as f64,
                (aisle_point[1] - approach[1]) as f64,
            ],
            [sign as f64, 0.0],
        );
        let cos = (h0[0] * h1[0] + h0[1] * h1[1]) / h0[0].hypot(h0[1]);
        assert!(
            cos < f64::from(car.straight_through_cos),
            "a square turn into place {i}"
        );
        clear(square(aisle_point, env), Some(k), "the turn into the place");
    }
    if let Some(entry) = layout.bay_anchor() {
        let truck = ProofClass::Freight.proof();
        let lane = layout.lane().expect("a lane with a bay");
        assert!((lane[2] - lane[0]) as f32 >= truck.min_gate * 1000.0);
        assert!(BAY_WIDTH_MM as f32 >= truck.min_bay[0] * 1000.0);
        assert!(BAY_LENGTH_MM as f32 >= truck.min_bay[1] * 1000.0);
        let (tw, tr) = (
            f64::from(truck.body_width) * 1000.0,
            f64::from(truck.body_length) * 500.0,
        );
        let tlead = (f64::from(truck.lead) * 1000.0) as i64;
        let approach = [entry[0], tlead];
        let aisle_point = [entry[0], entry[1] - tlead];
        let centre = [entry[0], entry[1] + BAY_LENGTH_MM / 2];
        // one straight line, the aisle point past the approach: no bend, so no square
        assert!(aisle_point[1] > approach[1], "{aisle_point:?} {approach:?}");
        clear(bay_rect(layout).expect("a bay"), None, "the bay");
        for (p, q) in [
            ([entry[0], -1], approach),
            (approach, aisle_point),
            (aisle_point, centre),
        ] {
            clear(corridor(p, q, tw, tr), None, "the truck's way");
        }
        // the bay's far end is the loading door
        assert_eq!(
            layout.loading_door(),
            Some([entry[0], entry[1] + BAY_LENGTH_MM])
        );
    }
}

// Places `shop` and checks everything that needs no allocator: `R` and every point of the site
// inside the plot (`check_site`); every point inside `R`; the setback surfaces on the street
// line and at least `SETBACK_MIN_RUN_M` long, the pad's paving 2 m inside `R`; surfaces apart;
// the lot proof's geometry.
fn placed(polygon: &[Point], front: &[bool], shop: &ShopInputs) -> ShopOnLand {
    let land = on(polygon, front, shop).expect("the shop takes the plot");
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

fn assert_layout(layout: &ShopLayout) {
    let need = layout.need();
    for p in frame_points(layout) {
        assert!(
            (0..=need.width).contains(&p[0]) && (0..=need.depth).contains(&p[1]),
            "{p:?} outside R"
        );
    }
    let mut rects = Vec::new();
    layout.surfaces(&mut rects);
    layout.recess(&[], &mut rects);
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
        assert!(
            ["porch", "recess"].contains(&s.name) || !overlaps(s.rect, layout.building()),
            "{} on the building",
            s.name
        );
        for t in &rects[k + 1..] {
            assert!(!overlaps(s.rect, t.rect), "{} meets {}", s.name, t.name);
        }
    }
    assert_proof_geometry(layout);
}

#[test]
fn every_shop_of_the_pack_takes_a_plain_parcel() {
    // name, R, front gap, columns and rows, the court's left edge, the lane
    type Row = (
        &'static str,
        (i64, i64),
        i64,
        (u8, u8),
        i64,
        Option<[i64; 4]>,
    );
    let expected: [Row; 5] = [
        ("barber_1", (15_000, 27_485), 15_000, (1, 4), 2_000, None),
        (
            "grocery_store_1",
            (39_000, 41_681),
            17_500,
            (3, 5),
            9_850,
            Some([4_750, 0, 9_250, 17_490]),
        ),
        (
            "hair_salon_1",
            (15_000, 28_400),
            15_000,
            (1, 4),
            2_000,
            None,
        ),
        ("kiosk_1", (15_000, 18_350), 10_000, (1, 2), 2_000, None),
        (
            "pharmacy_1",
            (31_030, 38_540),
            17_060,
            (2, 3),
            13_030,
            Some([7_930, 0, 12_430, 17_000]),
        ),
    ];
    let (polygon, front) = (rectangle(50_000, 60_000), street_first(4));
    for (i, (row, want)) in PACK.iter().zip(expected).enumerate() {
        assert_eq!(row.0, want.0);
        let shop = pack_shop(i);
        let land = placed(&polygon, &front, &shop);
        let layout = land.layout;
        let need = layout.need();
        assert_eq!((need.width, need.depth), want.1, "{}", row.0);
        assert_eq!(layout.front_gap(), want.2, "{}", row.0);
        assert_eq!(layout.court_size(), want.3, "{}", row.0);
        assert_eq!(layout.court()[0], want.4, "{}", row.0);
        assert_eq!(layout.lane(), want.5, "{}", row.0);
        // the building's front face at the front gap, the door where the asset has it
        let (w, d) = shop.size();
        let k = layout.building();
        assert_eq!((k[1], k[2] - k[0], k[3] - k[1]), (want.2, w, d));
        assert_eq!(
            layout.door(),
            [need.origin[0] + row.3[0], need.origin[1] + row.3[1]]
        );
        // R centred on the 50 m street
        assert_eq!(land.placed.rect.dir, [50_000, 0]);
        assert_eq!(
            land.placed.rect.along,
            i128::from((50_000 - need.width) * 50_000 / 2)
        );
    }
}

#[test]
fn the_grocery_by_coordinates() {
    let layout = ShopLayout::make(&shop("grocery_store_1"));
    // the box's left end 2 m in, the lane 2.75 m into it, the court 600 mm past the lane
    assert_eq!(layout.building(), [2_000, 17_500, 37_000, 38_681]);
    assert_eq!(layout.court(), [9_850, 3_750, 36_850, 17_500]);
    assert_eq!(
        [layout.aisle(0), layout.aisle(1)],
        [[14_850, 0, 20_850, 17_500], [30_850, 0, 36_850, 17_500]]
    );
    assert_eq!(
        [layout.column(0), layout.column(1), layout.column(2)],
        [
            [9_850, 3_750, 14_850, 16_250],
            [20_850, 3_750, 25_850, 16_250],
            [25_850, 3_750, 30_850, 16_250]
        ]
    );
    // place 0 nearest the building in the first column; place 5 the next column's first
    assert_eq!(layout.place(0), ([9_850, 13_750, 14_850, 16_250], 0));
    assert_eq!(layout.place_anchor(0), ([14_850, 15_000], -1));
    assert_eq!(layout.place(4), ([9_850, 3_750, 14_850, 6_250], 0));
    assert_eq!(layout.place_anchor(5), ([20_850, 15_000], 1));
    assert_eq!(layout.place(10), ([25_850, 13_750, 30_850, 16_250], 1));
    assert_eq!(layout.place_anchor(10), ([30_850, 15_000], -1));
    assert_eq!(layout.driveway(1), ([33_850, 0], 6_000));
    // the dock: the loading door 10 mm before the face, the bay against it
    assert_eq!(layout.loading_door(), Some([7_000, 17_490]));
    assert_eq!(layout.bay_anchor(), Some([7_000, 9_490]));
    // the main door 3.75 m behind the face, its walk along the face to the nearer aisle
    assert_eq!(layout.door(), [33_250, 21_250]);
    assert_eq!(
        layout.door_way(),
        [
            [33_250, 21_250],
            [33_250, 16_900],
            [33_850, 16_900],
            [33_850, 0]
        ]
    );
    assert_eq!(
        layout.stop_way(0),
        [
            [12_350, 15_000],
            [17_850, 15_000],
            [17_850, 16_900],
            [33_250, 16_900],
            [33_250, 21_250]
        ]
    );
    let mut rects = Vec::new();
    layout.surfaces(&mut rects);
    let named: Vec<(&str, [i64; 4], bool)> =
        rects.iter().map(|s| (s.name, s.rect, s.setback)).collect();
    assert_eq!(
        named,
        [
            ("aisle", [14_850, 0, 20_850, 3_750], true),
            ("aisle pad", [14_850, 3_750, 20_850, 16_300], false),
            ("aisle", [30_850, 0, 36_850, 3_750], true),
            ("aisle pad", [30_850, 3_750, 36_850, 16_300], false),
            ("places", [9_850, 3_750, 14_850, 16_300], false),
            ("places", [20_850, 3_750, 25_850, 16_300], false),
            ("places", [25_850, 3_750, 30_850, 16_300], false),
            ("front path", [9_850, 16_300, 36_850, 17_500], false),
            ("porch", [32_650, 17_500, 33_850, 21_250], false),
            ("lane", [4_750, 0, 9_250, 3_750], true),
            ("lane pad", [4_750, 3_750, 9_250, 17_490], false),
        ]
    );
}

#[test]
fn a_shop_without_a_loading_door_has_its_court_centred_and_no_dock() {
    let mut pharmacy = shop("pharmacy_1");
    pharmacy.dock = None;
    let layout = ShopLayout::make(&pharmacy);
    // the court's depth alone sets the front gap; the court centred on the box
    assert_eq!(layout.front_gap(), 12_500);
    assert_eq!(layout.need().width, 29_980);
    assert_eq!(
        layout.court()[0] - layout.building()[0],
        (25_980 - 16_000) / 2
    );
    assert!(layout.lane().is_none() && layout.bay_anchor().is_none());
    let site = layout.to_site(&pharmacy);
    assert!(
        site.anchors
            .iter()
            .all(|a| a.anchor_type != AnchorType::LoadingBay
                && a.vehicle_class.as_deref() != Some("freight"))
    );
    placed(&rectangle(40_000, 50_000), &street_first(4), &pharmacy);
}

#[test]
fn the_court_stands_on_the_main_doors_side_of_the_lane() {
    // the pharmacy turned about a: its main door left of its loading door
    let p = shop("pharmacy_1");
    let mirror = ShopInputs::of(
        [-p.box_hi[0], p.box_lo[1]],
        [-p.box_lo[0], p.box_hi[1]],
        [-p.door[0], p.door[1]],
        p.places,
        p.dock.map(|[a, b]| [-a, b]),
    );
    let (r, l) = (ShopLayout::make(&p), ShopLayout::make(&mirror));
    let width = r.need().width;
    assert_eq!(l.need().width, width);
    let flip = |x: [i64; 4]| [width - x[2], x[1], width - x[0], x[3]];
    assert_eq!(l.building(), flip(r.building()));
    assert_eq!(l.lane().map(flip), r.lane());
    assert_eq!(flip(l.court()), r.court());
    assert!(l.court()[2] + LANE_GAP_MM == l.lane().unwrap()[0]);
    placed(&rectangle(40_000, 50_000), &street_first(4), &mirror);
}

#[test]
fn just_large_enough_and_one_millimetre_less() {
    for (i, row) in PACK.iter().enumerate() {
        let s = pack_shop(i);
        let need = ShopLayout::make(&s).need();
        let (w, d) = (need.width, need.depth);
        let land = placed(&rectangle(w, d), &street_first(4), &s);
        assert_eq!(land.placed.rect.along, 0);
        // the building and the paving at least 2 m from either side line, one of them at it
        let layout = land.layout;
        let mut rects = Vec::new();
        layout.surfaces(&mut rects);
        let lo = rects
            .iter()
            .map(|s| s.rect[0])
            .chain([layout.building()[0]])
            .min();
        let hi = rects
            .iter()
            .map(|s| s.rect[2])
            .chain([layout.building()[2]])
            .max();
        assert_eq!((lo, hi), (Some(2_000), Some(w - 2_000)), "{}", row.0);
        assert_eq!(
            on(&rectangle(w - 1, d), &street_first(4), &s),
            Err(ShopRefusal::NoFit)
        );
        assert_eq!(
            on(&rectangle(w, d - 1), &street_first(4), &s),
            Err(ShopRefusal::NoFit)
        );
    }
}

#[test]
fn a_much_larger_parcel_takes_r_centred_in_its_room() {
    let kiosk = shop("kiosk_1");
    let land = placed(&rectangle(80_000, 90_000), &street_first(4), &kiosk);
    assert_eq!(land.placed.rect.along, (80_000 - 15_000) * 80_000 / 2);
}

#[test]
fn a_corner_parcel_takes_a_shop_along_its_first_frontage_run() {
    // the house tests' corner: the side street along x = 0, the curb return, the front street
    // along y = 0; R found first along the side street
    let polygon: Vec<Point> = vec![
        [0, 6_000],
        [6_000, 0],
        [45_000, 0],
        [45_000, 50_000],
        [0, 50_000],
    ];
    let front = vec![true, true, false, false, true];
    for name in ["barber_1", "pharmacy_1"] {
        let land = placed(&polygon, &front, &shop(name));
        assert_eq!(land.placed.rect.dir, [0, -44_000], "{name}");
    }
}

#[test]
fn a_joined_plot_holds_the_grocery_no_single_parcel_holds() {
    let grocery = shop("grocery_store_1");
    assert_eq!(
        on(&rectangle(22_000, 50_000), &street_first(4), &grocery),
        Err(ShopRefusal::NoFit)
    );
    // two such parcels joined (section 10.1): one polygon, the same steps
    let joined: Vec<Point> = vec![
        [0, 0],
        [22_000, 0],
        [44_000, 0],
        [44_000, 50_000],
        [22_000, 50_000],
        [0, 50_000],
    ];
    let mut front = vec![false; joined.len()];
    front[..2].fill(true);
    let land = placed(&joined, &front, &grocery);
    assert_eq!(land.placed.rect.along, (44_000 - 39_000) * 44_000 / 2);
}

/// Round P13t: every form of every pack shop is laid within `R`, its paving apart and 2 m inside
/// `R` on the pad, every place and the dock proven by the lot proof's geometry (with one gate,
/// each place by its own route through the lane); each ladder's rungs are as wide as the first
/// and no shallower than the rung before, and the first is round P13e2's layout.
#[test]
fn every_form_of_every_shop_is_laid_and_proven() {
    use super::super::{DriveSide, PlotForm, court_ladder};
    for i in 0..PACK.len() {
        let s = pack_shop(i);
        let first = ShopLayout::make(&s);
        assert_eq!(ShopLayout::of_form(&s, PlotForm::of_side(DriveSide::Right)), Some(first));
        for byte in (0..16u8).step_by(2) {
            let form = super::super::PlotForm::from_byte(byte).unwrap();
            let Some(layout) = ShopLayout::of_form(&s, form) else {
                assert!(s.dock.is_none() && byte & 2 != 0, "{i} {byte}");
                continue;
            };
            assert_layout(&layout);
            assert_eq!(layout.joined(), byte & 2 != 0, "{i} {byte}");
            assert_eq!(layout.need().width, first.need().width, "{i} {byte}: no wider");
        }
        let mut depth = 0;
        for form in court_ladder(s.dock.is_some()).into_iter().flatten() {
            let need = ShopLayout::of_form(&s, form).unwrap().need();
            assert!(need.depth >= depth, "{i} {form:?}");
            depth = need.depth;
        }
    }
}

#[test]
fn the_layout_is_made_again_from_its_saved_form_to_the_bit() {
    for i in 0..PACK.len() {
        let s = pack_shop(i);
        let layout = ShopLayout::make(&s);
        assert_eq!(layout.saved(), 0);
        assert_eq!(ShopLayout::from_saved(layout.saved(), &s), Ok(layout));
        assert_eq!(
            ShopLayout::from_saved(1, &s),
            Err(super::super::Refusal::BadSaved)
        );
        // round P13t: every form's byte gives its layout again; a left side's byte is refused
        for byte in 0..=u8::MAX {
            let form = super::super::PlotForm::from_byte(byte);
            match form.and_then(|form| ShopLayout::of_form(&s, form)) {
                Some(layout) => {
                    assert_eq!(layout.saved(), byte);
                    assert_eq!(ShopLayout::from_saved(byte, &s), Ok(layout));
                }
                None => assert!(ShopLayout::from_saved(byte, &s).is_err(), "{byte}"),
            }
        }
    }
    // round P13t: the form (3 bytes) after the layout's fields; `PARCEL-87`: the recess
    assert_eq!(std::mem::size_of::<ShopLayout>(), 68);
    // on a plot: R from the saved site, the pose again
    let land = placed(
        &rectangle(45_000, 50_000),
        &street_first(4),
        &shop("pharmacy_1"),
    );
    let need = land.layout.need();
    assert_eq!(land.placed.saved.rect(&need), land.placed.rect);
    assert_eq!(land.placed.saved.pose(&need), land.placed.pose);
}

#[test]
fn the_same_inputs_give_the_same_bytes() {
    let (polygon, front) = (rectangle(46_000, 52_000), street_first(4));
    for i in 0..PACK.len() {
        let (a, b) = (
            on(&polygon, &front, &pack_shop(i)),
            on(&polygon, &front, &pack_shop(i)),
        );
        assert_eq!(a, b);
        let (sa, sb) = (
            a.unwrap().layout.to_site(&pack_shop(i)),
            b.unwrap().layout.to_site(&pack_shop(i)),
        );
        assert_eq!(format!("{sa:?}"), format!("{sb:?}"));
    }
}

#[test]
fn to_site_gives_the_layout_in_the_manifests_types_inside_its_lot() {
    for (i, row) in PACK.iter().enumerate() {
        let s = pack_shop(i);
        let layout = ShopLayout::make(&s);
        let site = layout.to_site(&s);
        let [lo, hi] = site.lot;
        let need = layout.need();
        assert_eq!(
            ((hi[0] - lo[0]) * 1000.0).round() as i64,
            need.width,
            "{}",
            row.0
        );
        assert_eq!(
            ((hi[1] - lo[1]) * 1000.0).round() as i64,
            need.depth,
            "{}",
            row.0
        );
        let inside = |p: [f32; 2]| {
            p[0] >= lo[0] - 1e-3
                && p[0] <= hi[0] + 1e-3
                && p[1] >= lo[1] - 1e-3
                && p[1] <= hi[1] + 1e-3
        };
        // entrance, car Driveways, the gate, places, the bay
        let aisles = usize::from(layout.aisles());
        let docked = usize::from(row.5.is_some());
        let mut types = vec![AnchorType::Entrance];
        types.extend(std::iter::repeat_n(AnchorType::Driveway, aisles + docked));
        types.extend(std::iter::repeat_n(AnchorType::Parking, usize::from(row.4)));
        types.extend(std::iter::repeat_n(AnchorType::LoadingBay, docked));
        let got: Vec<AnchorType> = site.anchors.iter().map(|a| a.anchor_type).collect();
        assert_eq!(got, types, "{}", row.0);
        for a in &site.anchors[1..] {
            assert!(inside([a.position[0], a.position[2]]), "{}", row.0);
            let f = a.forward;
            assert_eq!(f[0].abs() + f[2].abs(), 1.0);
            match a.anchor_type {
                AnchorType::Driveway => {
                    assert_eq!(f, [0.0, 0.0, -1.0]);
                    let freight = a.vehicle_class.as_deref() == Some("freight");
                    let width = if freight { 4.5 } else { 6.0 };
                    assert_eq!(a.width_m, Some(width));
                }
                AnchorType::Parking => {
                    assert_eq!((a.width_m, a.length_m), (Some(2.5), Some(5.0)));
                    assert_eq!(f[2], 0.0, "square to the aisle");
                }
                AnchorType::LoadingBay => {
                    assert_eq!((a.width_m, a.length_m), (Some(3.5), Some(8.0)));
                    assert_eq!(a.stand, Some(BayStand::TailIn));
                    assert!(a.route_in.is_empty() && a.route_out.is_empty() && a.exit.is_none());
                    // its far end is the loading door as the asset states it
                    let far = [a.position[0], a.position[2] - 8.0];
                    let [da, db] = row.5.expect("a loading door");
                    assert!((far[0] - da as f32 / 1000.0).abs() < 1e-4);
                    assert!((far[1] + db as f32 / 1000.0).abs() < 1e-4);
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
        assert!(way.iter().all(|&p| inside(p)));
        assert_eq!(site.stop_ways.len(), usize::from(row.4));
        for (k, (index, way)) in site.stop_ways.iter().enumerate() {
            assert_eq!(*index as usize, 1 + aisles + docked + k);
            assert_eq!(
                site.anchors[*index as usize].anchor_type,
                AnchorType::Parking
            );
            assert_eq!(*way.last().unwrap(), door);
            assert!(way.iter().all(|&p| inside(p)));
            assert!(way.windows(2).all(|w| w[0] != w[1]));
        }
    }
}

#[test]
fn a_shops_border_is_the_house_recipes() {
    let polygon = rectangle(45_000, 50_000);
    let front = street_first(4);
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
        ([0, 750], [45_000, 750], true)
    );
}

// One form of a court plot's paving for round P13p's rule ([`super::super::paved`]): the recipe's
// surfaces, then the doors' paths `paths` lays (round P13m).
fn paved_form(
    name: String,
    layout: &ShopLayout,
    paths: &crate::simulation::parcels::plot::door_paths::DoorPaths,
) -> super::super::paved::Paved {
    let mut rects = Vec::new();
    layout.surfaces(&mut rects);
    layout.lane_joint(&mut rects);
    let mut rects: Vec<[i64; 4]> = rects.iter().map(|s| s.rect).collect();
    let own = rects.len();
    let need = layout.need();
    let paving = rects.clone();
    paths.pave(need.origin, layout.building(), &paving, |r| rects.push(r), |_, _| {});
    let mut recess = Vec::new();
    layout.recess(&rects[own..], &mut recess);
    rects.extend(recess.iter().map(|s| s.rect));
    super::super::paved::Paved {
        name,
        rects,
        paths: own,
        building: layout.building(),
        need,
    }
}

/// Round P13p's cases of the shop recipe ([`super::super::paved`]): every shop of the pack and
/// its mirror (the court on the lane's other side) in every form it takes, and every shop of the
/// doors pack with the paths to its service doors (round P13m).
pub(in crate::simulation::parcels::plot) fn paved_forms(out: &mut Vec<super::super::paved::Paved>) {
    use crate::assets::AssetRegistry;
    use crate::nodes::sim::core::street_scene::doors_entries;
    use crate::simulation::buildings::allocator::BuildingAllocator;
    use crate::simulation::parcels::plot::PlotForm;
    use crate::simulation::parcels::plot::door_paths::DoorPaths;
    let none = DoorPaths::default();
    for (i, row) in PACK.iter().enumerate() {
        let p = pack_shop(i);
        let mirror = ShopInputs::of(
            [-p.box_hi[0], p.box_lo[1]],
            [-p.box_lo[0], p.box_hi[1]],
            [-p.door[0], p.door[1]],
            p.places,
            p.dock.map(|[a, b]| [-a, b]),
        );
        for (side, shop) in [("", p), (" mirrored", mirror)] {
            for form in (0..PlotForm::COUNT).map(PlotForm::of_index) {
                if let Some(layout) = ShopLayout::of_form(&shop, form) {
                    let name = format!("{}{side} form {}", row.0, form.index());
                    out.push(paved_form(name, &layout, &none));
                }
            }
        }
    }
    let catalog = crate::simulation::economy::definitions::load_runtime_economy_catalog().unwrap();
    let mut registry = AssetRegistry::new();
    let mut ids = Vec::new();
    for (pack, manifest, dir) in doors_entries().expect("the doors pack") {
        // the drafted stations state no pump island and are refused (`forecourt_tests`)
        let id = manifest.asset_id.as_str();
        if id.starts_with("building.commercial") && !id.contains("station") {
            ids.push(manifest.qualified_id(&pack));
            registry.register(&pack, manifest, dir);
        }
    }
    for id in ids {
        let entry = registry.get(&id).expect("registered");
        let workers = BuildingAllocator::staff_places_of(Some(entry), &catalog).unwrap();
        let plot = ShopPlot::read(entry, workers).expect("served");
        for form in (0..PlotForm::COUNT).map(PlotForm::of_index) {
            if let Some(layout) = plot.layout_of(form) {
                let name = format!("doors pack {id} form {}", form.index());
                out.push(paved_form(name, layout, &plot.paths));
            }
        }
    }
}

// The recessed box of the industry recipe's tests with the footprint `rings`, read as a shop.
fn recessed(rings: Vec<Vec<[f32; 2]>>) -> ShopInputs {
    use super::super::industry::tests::{recessed_manifest, registered};
    ShopInputs::read(&registered(recessed_manifest(rings)), 6).expect("served")
}

/// `PARCEL-87`: a shop's front door in a clear recess has its bay 5 cm before the door at every
/// rung, own gates and one gate, on the lot proof's geometry; with the recess forced to 0 every
/// form's layout and site are the same in all but the bay, and the plot gains one surface, the
/// bay's width of asphalt from the face to the bay's end.
#[test]
fn a_shops_front_door_in_a_clear_recess_has_its_bay_at_the_door() {
    use super::super::court_ladder;
    use super::super::industry::tests::RECESSED;
    let shop = recessed(vec![RECESSED.to_vec()]);
    let recess = 6_000 - DOCK_WALL_CLEARANCE_MM;
    assert_eq!((shop.dock, shop.recess), (Some([-9_000, -10_000]), recess));
    let mut at_face = shop.clone();
    at_face.recess = 0;
    let mut walks = [0, 0];
    for form in court_ladder(true).into_iter().flatten() {
        let [layout, before] = [&shop, &at_face].map(|s| ShopLayout::of_form(s, form).unwrap());
        walks[usize::from(layout.joined())] += 1;
        assert_layout(&layout);
        let door = layout.loading_door().unwrap();
        assert_eq!(layout.local_mm(door), [-9_000, 4_000 + DOCK_WALL_CLEARANCE_MM], "{form:?}");
        assert_eq!((layout.need(), layout.lane()), (before.need(), before.lane()), "{form:?}");
        let [mut rects, mut was] = [Vec::new(), Vec::new()];
        layout.surfaces(&mut rects);
        before.surfaces(&mut was);
        assert_eq!(rects, was, "{form:?}");
        rects.clear();
        layout.recess(&[], &mut rects);
        before.recess(&[], &mut rects);
        let want = ShopSurface {
            rect: [door[0] - BAY_WIDTH_MM / 2, layout.front_gap(), door[0] + BAY_WIDTH_MM / 2, door[1]],
            material: crate::assets::SiteSurfaceMaterial::Asphalt,
            setback: false,
            name: "recess",
        };
        assert_eq!(rects, [want], "{form:?}");
        let [mut site, mut old] = [layout.to_site(&shop), before.to_site(&at_face)];
        let [bay, bay_was] = [&mut site, &mut old].map(|s| s.anchors.pop().expect("the bay"));
        assert_eq!(bay.anchor_type, AnchorType::LoadingBay);
        assert!((bay_was.position[2] - bay.position[2] - 5.95).abs() < 1e-5, "{form:?}");
        assert_eq!(format!("{site:?}"), format!("{old:?}"), "{form:?}: the rest of the site");
    }
    assert!(walks[0] > 0 && walks[1] > 0, "{walks:?}");
    placed(&rectangle(60_000, 60_000), &street_first(4), &shop);
}

/// `PARCEL-87`: a shop's door behind a wall the bay would meet, behind a wall round the whole
/// strip or of an asset without a footprint is served at the face, layout and site as before to
/// the bit (the rule is the industry recipe's, whose tests hold its edges).
#[test]
fn a_shops_front_door_behind_a_wall_is_served_at_the_face() {
    use super::super::industry::tests::RECESSED;
    let rect = |x0: f32, z0: f32, x1: f32, z1: f32| vec![[x0, z0], [x1, z0], [x1, z1], [x0, z1]];
    let mut at_face = recessed(vec![RECESSED.to_vec()]);
    at_face.recess = 0;
    let before = ShopLayout::make(&at_face);
    for (name, rings) in [
        ("a step in the bay", vec![RECESSED.to_vec(), rect(-7.5, 6.0, -7.0, 7.0)]),
        ("a wall round it all", vec![rect(-15.0, -10.0, 15.0, 10.0)]),
        ("no footprint", vec![]),
    ] {
        let shop = recessed(rings);
        assert_eq!(shop.recess, 0, "{name}");
        let layout = ShopLayout::make(&shop);
        assert_eq!(layout, before, "{name}");
        let [site, was] = [layout.to_site(&shop), before.to_site(&at_face)];
        assert_eq!(format!("{site:?}"), format!("{was:?}"), "{name}");
    }
}

/// `PARCEL-87`: the recess's paving is cut round the paths that cross it: one across the whole
/// recess leaves the piece before and the piece behind, one along its end or its face one piece,
/// one that ends inside it the pieces beside it too, one outside nothing; the pieces and the
/// paths are apart and cover the recess whole.
#[test]
fn the_recess_is_paved_round_the_paths_that_cross_it() {
    use super::super::industry::tests::RECESSED;
    let layout = ShopLayout::make(&recessed(vec![RECESSED.to_vec()]));
    let [a, end] = layout.loading_door().unwrap();
    let (face, x0, x1) = (layout.front_gap(), a - BAY_WIDTH_MM / 2, a + BAY_WIDTH_MM / 2);
    let whole = [x0, face, x1, end];
    let across = [x0 - 5_000, face + 2_000, x1 + 250, face + 3_200];
    let second = [x0 - 5_000, face + 4_000, x1, face + 5_200];
    for (name, paths, want) in [
        ("none", vec![], vec![whole]),
        ("outside", vec![[x0 - 5_000, face, x0, end]], vec![whole]),
        ("across", vec![across], vec![[x0, face, x1, across[1]], [x0, across[3], x1, end]]),
        ("a millimetre before it", vec![[x0, face + 1, x1, end]], vec![[x0, face, x1, face + 1]]),
        ("along the end", vec![[x0, end - 1_200, x1, end + 9]], vec![[x0, face, x1, end - 1_200]]),
        (
            "two",
            vec![across, second],
            vec![[x0, face, x1, across[1]], [x0, across[3], x1, second[1]], [x0, second[3], x1, end]],
        ),
        (
            "from the back",
            vec![[x0 + 900, face + 100, x0 + 2_100, end]],
            vec![
                [x0, face, x1, face + 100],
                [x0, face + 100, x0 + 900, end],
                [x0 + 2_100, face + 100, x1, end],
            ],
        ),
    ] {
        let mut out = Vec::new();
        layout.recess(&paths, &mut out);
        let got: Vec<[i64; 4]> = out.iter().map(|s| s.rect).collect();
        assert_eq!(got, want, "{name}");
        let all = [got, paths].concat();
        assert!(covered(whole, &all), "{name}");
        for (i, r) in all.iter().enumerate() {
            assert!(all[i + 1..].iter().all(|s| !overlaps(*r, *s)), "{name}: {r:?}");
        }
    }
}
