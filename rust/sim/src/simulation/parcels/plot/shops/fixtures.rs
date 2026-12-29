// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `shops::tests` that other test modules use too.

#[cfg(test)]
use crate::simulation::parcels::place::Plot;
#[cfg(test)]
use crate::simulation::parcels::plot::shops::{
    BAY_LENGTH_MM, BAY_WIDTH_MM, ShopOnLand, ShopRefusal, plot_shop_on,
};
use crate::simulation::parcels::plot::shops::inputs::ShopInputs;
use crate::simulation::parcels::plot::shops::layout::ShopLayout;
#[cfg(test)]
use crate::simulation::parcels::plot::shops::plot::ShopPlot;
#[cfg(test)]
use crate::simulation::parcels::rect::RectScratch;
#[cfg(test)]
use crate::simulation::parcels::types::Point;
#[cfg(test)]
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

#[cfg(test)]
pub(super) fn shop(name: &str) -> ShopInputs {
    pack_shop(PACK.iter().position(|row| row.0 == name).expect("a shop"))
}

/// The recipe rectangle `W x D` of each shop of [`PACK`], by name: what the landing cut's record
/// reads (`docs/parcels.md` section 20.28).
pub fn pack_needs() -> Vec<(&'static str, i64, i64)> {
    (0..PACK.len())
        .map(|i| {
            let need = ShopLayout::make(&pack_shop(i)).need();
            (PACK[i].0, need.width, need.depth)
        })
        .collect()
}

#[cfg(test)]
/// The pack's shops as read from the pack equal [`PACK`].
pub(super) fn assert_pack_table(shops: &[crate::simulation::parcels::plot::shops::price_fixtures::PackShop]) {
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

#[cfg(test)]
/// Every point of a layout's site in asset-local millimetres: the surfaces' corners, the
/// Driveways, each place's and the bay's corners, the door way and the stop ways.
pub(super) fn layout_points(layout: &ShopLayout) -> Vec<[i64; 2]> {
    frame_points(layout)
        .iter()
        .map(|&p| layout.local_mm(p))
        .collect()
}

#[cfg(test)]
fn corners(r: [i64; 4]) -> [[i64; 2]; 4] {
    [[r[0], r[1]], [r[2], r[1]], [r[2], r[3]], [r[0], r[3]]]
}

#[cfg(test)]
// The same points in R's frame.
pub(super) fn frame_points(layout: &ShopLayout) -> Vec<[i64; 2]> {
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

#[cfg(test)]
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

#[cfg(test)]
pub(in crate::simulation::parcels::plot) fn rectangle(w: i64, d: i64) -> Vec<Point> {
    vec![[0, 0], [w, 0], [w, d], [0, d]]
}

#[cfg(test)]
pub(in crate::simulation::parcels::plot) fn street_first(n: usize) -> Vec<bool> {
    let mut front = vec![false; n];
    front[0] = true;
    front
}

#[cfg(test)]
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

#[cfg(test)]
pub(in crate::simulation::parcels::plot) fn on(polygon: &[Point], front: &[bool], shop: &ShopInputs) -> Result<ShopOnLand, ShopRefusal> {
    plot_shop_on(&plot(polygon, front), shop, &mut RectScratch::default())
}

#[cfg(test)]
// Open overlap of two rectangles: touching edges do not overlap.
pub(in crate::simulation::parcels::plot) fn overlaps(r: [i64; 4], s: [i64; 4]) -> bool {
    r[0] < s[2] && s[0] < r[2] && r[1] < s[3] && s[1] < r[3]
}

#[cfg(test)]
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

#[cfg(test)]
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

#[cfg(test)]
pub(in crate::simulation::parcels::plot) fn square(c: [i64; 2], side: f64) -> [i64; 4] {
    let h = side / 2.0;
    [
        (c[0] as f64 - h).floor() as i64,
        (c[1] as f64 - h).floor() as i64,
        (c[0] as f64 + h).ceil() as i64,
        (c[1] as f64 + h).ceil() as i64,
    ]
}

#[cfg(test)]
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

#[cfg(test)]
// One form of a court plot's paving for round P13p's rule ([`super::super::paved`]): the recipe's
// surfaces, then the doors' paths `paths` lays (round P13m).
fn paved_form(
    name: String,
    layout: &ShopLayout,
    paths: &crate::simulation::parcels::plot::door_paths::DoorPaths,
) -> crate::simulation::parcels::plot::paved_fixtures::Paved {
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
    crate::simulation::parcels::plot::paved_fixtures::Paved {
        name,
        rects,
        paths: own,
        building: layout.building(),
        need,
    }
}

#[cfg(test)]
/// Round P13p's cases of the shop recipe ([`super::super::paved`]): every shop of the pack and
/// its mirror (the court on the lane's other side) in every form it takes, and every shop of the
/// doors pack with the paths to its service doors (round P13m).
pub(in crate::simulation::parcels::plot) fn paved_forms(out: &mut Vec<crate::simulation::parcels::plot::paved_fixtures::Paved>) {
    use crate::assets::AssetRegistry;
    use crate::assets::test_pack::doors_entries;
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
