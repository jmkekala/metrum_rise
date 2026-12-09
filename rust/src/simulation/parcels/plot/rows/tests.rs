// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the row-house recipe (`docs/parcels.md` section 21.4a) by coordinates: both row
//! houses of the Kuopio pack (the inputs as the pack gives them, [`PACK`], checked against the
//! pack itself by the ignored price list) in the old form of the manifest (one entrance), the
//! doors pack's row house in the new form (an entrance a dwelling, read from its manifest) and
//! the frozen pack's in the old (read from its manifest, its garden fences among its walls), on a
//! plain joined plot, a corner, a much larger plot, just large enough and one millimetre less,
//! with the court at either end; every placed layout through the lot proof's stage A geometry as
//! the shop recipe's tests read it, every door reached by a way on paving that crosses no wall;
//! the layout again from its saved byte, determinism, the conversion to the manifest's types, the
//! border and the refusals.

use super::super::border::{BorderScratch, border_stretches};
use super::super::shops::tests::{
    corridor, covered, overlaps, plot, rectangle, square, street_first,
};
use super::super::shops::{SETBACK_RUN_MM, ShopSurface};
use super::super::{DOOR_RECESS_MM, DriveSide};
use super::*;
use crate::assets::asset::validation::SETBACK_MIN_RUN_M;
use crate::assets::{AnchorType, AssetEntry, AssetManifest, AssetRegistry};
use crate::nodes::sim::core::street_scene::{DOORS_PACK, TEST_PACK, doors_entries, frozen_entries};
use crate::simulation::parcels::place::tests::check_site;
use crate::simulation::parcels::types::Point;
use crate::simulation::parking::validation::ProofClass;

// id, box low corner, box high corner, main door, households
type PackRow = (&'static str, [i64; 2], [i64; 2], [i64; 2], u8);

/// The Kuopio pack's row houses (0.3.1, read on 2026-12-09): id, building box `[A0, B0]`,
/// `[A1, B1]`, the main door and the households, in the need's frame from the asset's origin,
/// millimetres. Both front `+Z`, state one entrance (the old form) and open it on the front face.
pub(super) const PACK: [PackRow; 2] = [
    (
        "rowhouse_1",
        [-19354, -8425],
        [17427, 6701],
        [2530, -6410],
        6,
    ),
    (
        "rowhouse_2",
        [-14814, -6763],
        [16567, 8678],
        [4850, -6450],
        4,
    ),
];

fn pack_row(name: &str) -> RowInputs {
    let (_, lo, hi, door, n) = PACK[PACK.iter().position(|r| r.0 == name).expect("a row")];
    RowInputs::of(lo, hi, &[door], n)
}

/// The pack's row houses as read from the pack equal [`PACK`].
pub(super) fn assert_pack_table(rows: &[(String, RowInputs)]) {
    assert_eq!(rows.len(), PACK.len());
    for ((id, i), row) in rows.iter().zip(PACK) {
        assert!(id.ends_with(&format!(".{}", row.0)), "{id} {}", row.0);
        assert_eq!(
            (i.front, i.box_lo, i.box_hi, &*i.doors, i.places),
            ([0, 1], row.1, row.2, &[row.3][..], row.4),
            "{id}"
        );
    }
}

// The registry entry of `manifest`, as the game registers it (its walls made).
fn entry(pack: &str, manifest: AssetManifest) -> AssetEntry {
    let id = manifest.qualified_id(pack);
    let mut registry = AssetRegistry::new();
    registry.register(pack, manifest, String::new());
    registry.get(&id).expect("registered").clone()
}

const ROW_HOUSE: &str = "building.residential.rowhouse_1";

// The doors pack's row house: six entrances, one a dwelling (the new form).
fn doors_manifest() -> AssetManifest {
    let entries = doors_entries().expect("the doors pack");
    (entries.into_iter())
        .find(|(_, m, _)| m.asset_id == ROW_HOUSE)
        .expect("its row house")
        .1
}

// The frozen pack's row house: one entrance for six dwellings (the old form), its garden fences
// among its footprint's rings.
fn frozen_manifest() -> AssetManifest {
    let entries = frozen_entries().expect("the frozen pack");
    (entries.into_iter())
        .find(|(_, m, _)| m.asset_id == ROW_HOUSE)
        .expect("its row house")
        .1
}

fn doors_entry() -> AssetEntry {
    entry(DOORS_PACK, doors_manifest())
}

fn doors_row() -> RowInputs {
    RowInputs::read(&doors_entry()).expect("the doors pack's row house is served")
}

const KEY: u64 = 0x5EED;

fn on(polygon: &[Point], front: &[bool], row: &RowInputs) -> Result<RowOnLand, RowRefusal> {
    plot_row_on(
        &plot(polygon, front),
        KEY,
        3,
        row,
        &mut RectScratch::default(),
    )
}

// Two street parcels of the houses' strips joined (section 10.2), `w` wide each, 40 m deep.
fn joined(w: i64) -> (Vec<Point>, Vec<bool>) {
    let polygon = vec![
        [0, 0],
        [w, 0],
        [2 * w, 0],
        [2 * w, 40_000],
        [w, 40_000],
        [0, 40_000],
    ];
    let mut front = vec![false; polygon.len()];
    front[..2].fill(true);
    (polygon, front)
}

fn corners(r: [i64; 4]) -> [[i64; 2]; 4] {
    [[r[0], r[1]], [r[2], r[1]], [r[2], r[3]], [r[0], r[3]]]
}

fn paving(layout: &RowLayout, row: &RowInputs) -> Vec<ShopSurface> {
    let mut rects = Vec::new();
    layout.surfaces(row, &mut rects);
    rects
}

// Every way of the layout in R's frame: each door's to the street, then each place's stop way.
fn ways(layout: &RowLayout, row: &RowInputs) -> Vec<Vec<[i64; 2]>> {
    let mut out: Vec<Vec<[i64; 2]>> = (0..row.entrances())
        .map(|j| layout.door_way(j, row).to_vec())
        .collect();
    out.extend((0..layout.places()).map(|i| layout.stop_way(i, row).to_vec()));
    out
}

// Every point of a layout's site in R's frame: the surfaces' corners, the Driveways, each
// place's corners, every way's points.
fn frame_points(layout: &RowLayout, row: &RowInputs) -> Vec<[i64; 2]> {
    let mut points: Vec<[i64; 2]> = paving(layout, row)
        .iter()
        .flat_map(|s| corners(s.rect))
        .collect();
    for i in 0..layout.places() {
        points.extend(corners(layout.place(i).0));
    }
    for g in 0..layout.aisles() {
        points.push(layout.driveway(g).0);
    }
    points.extend(ways(layout, row).into_iter().flatten());
    points
}

/// Every point of a layout's site in asset-local millimetres ([`frame_points`] through the
/// need's turn).
pub(super) fn site_points(layout: &RowLayout, row: &RowInputs) -> Vec<[i64; 2]> {
    (frame_points(layout, row).iter())
        .map(|&p| layout.local_mm(p))
        .collect()
}

// The lot proof's stage A as `validate_bay` reads it, the shop recipe's tests' check of a court:
// every place through its aisle's Driveway, the bay at least the car's least bay and on paving;
// each leg's corridor (the body's width, the leg plus a body length) on paving, clear of the
// building box and of every other place; the car's turning square at its approach always and at
// the turn into the place, which bends over 30 degrees. Shapes leaving `R` on the street side
// (the gate's leg over the verge) are clipped to `b >= 0`.
fn assert_proof_geometry(layout: &RowLayout, row: &RowInputs) {
    let paving: Vec<[i64; 4]> = paving(layout, row).iter().map(|s| s.rect).collect();
    let building = layout.building();
    let places: Vec<[i64; 4]> = (0..layout.places()).map(|i| layout.place(i).0).collect();
    let clear = |r: [i64; 4], own: Option<usize>, what: &str| {
        let r = [r[0], r[1].max(0), r[2], r[3]];
        assert!(covered(r, &paving), "{what} {r:?} leaves the paving");
        assert!(!overlaps(r, building), "{what} {r:?} meets the building");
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
    for g in 0..layout.aisles() {
        let (at, width) = layout.driveway(g);
        assert_eq!(at[1], 0);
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
        assert!((r[2] - r[0]) as f32 >= car.min_bay[1] * 1000.0, "place {i}");
        assert!((r[3] - r[1]) as f32 >= car.min_bay[0] * 1000.0, "place {i}");
        clear(r, Some(k), "a place");
        let centre = [anchor[0] + sign * (r[2] - r[0]) / 2, anchor[1]];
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
        let h0 = [
            (aisle_point[0] - approach[0]) as f64,
            (aisle_point[1] - approach[1]) as f64,
        ];
        let cos = h0[0] * sign as f64 / h0[0].hypot(h0[1]);
        assert!(
            cos < f64::from(car.straight_through_cos),
            "a square turn into place {i}"
        );
        clear(square(aisle_point, env), Some(k), "the turn into the place");
    }
}

// Whether the closed segments `p q` and `r s` meet. Exact in `i128`. O(1).
fn segments_meet(p: [i64; 2], q: [i64; 2], r: [i64; 2], s: [i64; 2]) -> bool {
    let orient = |a: [i64; 2], b: [i64; 2], c: [i64; 2]| {
        let v = i128::from(b[0] - a[0]) * i128::from(c[1] - a[1])
            - i128::from(b[1] - a[1]) * i128::from(c[0] - a[0]);
        v.signum()
    };
    let within = |a: [i64; 2], b: [i64; 2], c: [i64; 2]| {
        (a[0].min(b[0])..=a[0].max(b[0])).contains(&c[0])
            && (a[1].min(b[1])..=a[1].max(b[1])).contains(&c[1])
    };
    let (d1, d2, d3, d4) = (
        orient(r, s, p),
        orient(r, s, q),
        orient(p, q, r),
        orient(p, q, s),
    );
    (d1 * d2 < 0 && d3 * d4 < 0)
        || (d1 == 0 && within(r, s, p))
        || (d2 == 0 && within(r, s, q))
        || (d3 == 0 && within(p, q, r))
        || (d4 == 0 && within(p, q, s))
}

// Every way reaches its door on paving and crosses no wall of `walls` (rings in R's frame): each
// leg, all axis-aligned, lies on the paving (a 2 mm band round it covered), and no wall edge
// meets a leg, the leg into the door shortened by `DOOR_RECESS_MM` at the door (the walk test's
// recess: a door stands on its wall).
fn assert_ways_reach_their_doors(layout: &RowLayout, row: &RowInputs, walls: &[Vec<[i64; 2]>]) {
    let paving: Vec<[i64; 4]> = paving(layout, row).iter().map(|s| s.rect).collect();
    let all = ways(layout, row);
    for (k, way) in all.iter().enumerate() {
        // door ways run from the door, stop ways to it
        let door_first = k < row.entrances();
        let door = if door_first {
            way[0]
        } else {
            way[way.len() - 1]
        };
        // one door a building (round P13r2): every stop way ends at the main door
        let expected = layout.door(if door_first { k } else { 0 }, row);
        assert_eq!(door, expected, "way {k} ends at its door");
        for (n, leg) in way.windows(2).enumerate() {
            let (mut p, mut q) = (leg[0], leg[1]);
            if p == q {
                continue;
            }
            assert!(p[0] == q[0] || p[1] == q[1], "way {k} leg {n} is square");
            // a 2 mm band across the leg, its length the leg's
            let (across_a, across_b) = (i64::from(p[0] == q[0]), i64::from(p[1] == q[1]));
            let band = [
                p[0].min(q[0]) - across_a,
                p[1].min(q[1]) - across_b,
                p[0].max(q[0]) + across_a,
                p[1].max(q[1]) + across_b,
            ];
            assert!(
                covered(band, &paving),
                "way {k} leg {n} {leg:?} off the paving"
            );
            // the leg into the door: shortened at the door by the recess
            let into_door = (door_first && n == 0) || (!door_first && n + 2 == way.len());
            if into_door {
                let (d, o) = if door_first { (&mut p, q) } else { (&mut q, p) };
                let step = (o[1] - d[1]).signum() * DOOR_RECESS_MM;
                if (o[1] - d[1]).abs() <= DOOR_RECESS_MM {
                    continue;
                }
                d[1] += step;
            }
            for ring in walls {
                for m in 0..ring.len() {
                    let (r, s) = (ring[m], ring[(m + 1) % ring.len()]);
                    assert!(!segments_meet(p, q, r, s), "way {k} leg {n} crosses a wall");
                }
            }
        }
    }
}

// The asset's yard walls in R's frame, rounded to the millimetre.
fn frame_walls(entry: &AssetEntry, layout: &RowLayout) -> Vec<Vec<[i64; 2]>> {
    let need = layout.need();
    let f = need.front.map(i64::from);
    let mm = |v: f32| (f64::from(v) * 1000.0).round() as i64;
    let walls = entry.walls.as_ref().expect("walls");
    walls
        .yard()
        .map(|ring| {
            ring.iter()
                .map(|v| {
                    let [x, z] = [mm(v[0]), mm(v[1])];
                    let [a, b] = [x * f[1] - z * f[0], -x * f[0] - z * f[1]];
                    [need.origin[0] + a, need.origin[1] + b]
                })
                .collect()
        })
        .collect()
}

// Places `row` and checks everything that needs no allocator: `R` and every point of the site
// inside the plot (`check_site`); the layout's own checks ([`assert_layout`]).
fn placed(polygon: &[Point], front: &[bool], row: &RowInputs) -> RowOnLand {
    let land = on(polygon, front, row).expect("the row house takes the plot");
    let layout = &land.layout;
    let points = site_points(layout, row);
    if let Err(why) = check_site(&plot(polygon, front), &layout.need(), &land.placed, &points) {
        panic!("{why}");
    }
    assert_layout(layout, row);
    land
}

// Every point inside `R`; the setback surfaces on the street line and at least
// `SETBACK_MIN_RUN_M` long; every pad surface at least the setback run in and 2 m inside `R`'s
// sides and back; no two surfaces overlapping; no paving on the box but the porches; the court
// clear of the box; the lot proof's stage A; every door reached on paving.
fn assert_layout(layout: &RowLayout, row: &RowInputs) {
    let need = layout.need();
    for p in frame_points(layout, row) {
        assert!(
            (0..=need.width).contains(&p[0]) && (0..=need.depth).contains(&p[1]),
            "{p:?} outside R"
        );
    }
    let rects = paving(layout, row);
    let porches = rects.iter().filter(|s| s.name == "porch").count();
    let behind = (0..row.entrances())
        .filter(|&j| layout.door(j, row)[1] > layout.front_gap())
        .count();
    assert_eq!(porches, behind, "a porch to each door behind the face");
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
            s.name == "porch" || !overlaps(s.rect, layout.building()),
            "{} on the building",
            s.name
        );
        for t in &rects[k + 1..] {
            assert!(!overlaps(s.rect, t.rect), "{} meets {}", s.name, t.name);
        }
    }
    assert!(!overlaps(layout.court(), layout.building()));
    assert_proof_geometry(layout, row);
    assert_ways_reach_their_doors(layout, row, &[]);
}

/// Bar P13r1-2: both row houses of the pack (one entrance) and the doors pack's (one a
/// dwelling) on a plain joined plot of two house parcels no single one holds: `R`, the front
/// gap, the court and its end, the box, centred.
#[test]
fn every_row_house_takes_a_plain_joined_plot() {
    // (row, R, court c x r, the box placed, the court's left edge on the right)
    let cases = [
        (
            pack_row("rowhouse_1"),
            (40_781, 29_626),
            (2, 3),
            [2_000, 12_500, 38_781, 27_626],
            22_781,
        ),
        (
            pack_row("rowhouse_2"),
            (35_381, 27_441),
            (2, 2),
            [2_000, 10_000, 33_381, 25_441],
            17_381,
        ),
        (
            doors_row(),
            (40_780, 29_626),
            (2, 3),
            [2_000, 12_500, 38_780, 27_626],
            22_780,
        ),
    ];
    for (row, size, court, building, left) in cases {
        assert_eq!(row.recipe_size(), size);
        let (polygon, front) = joined(23_000);
        assert_eq!(
            on(&rectangle(23_000, 40_000), &street_first(4), &row),
            Err(RowRefusal::NoFit)
        );
        let land = placed(&polygon, &front, &row);
        assert_eq!(
            land.placed.rect.along,
            i128::from((46_000 - size.0) * 46_000 / 2)
        );
        for end in [DriveSide::Right, DriveSide::Left] {
            let layout = RowLayout::make(&row, end);
            assert_eq!((layout.need().width, layout.need().depth), size);
            assert_eq!(layout.court_size(), court);
            assert_eq!(layout.building(), building);
            assert_eq!(layout.front_gap(), building[1]);
            let [c0, _, c1, _] = layout.court();
            match end {
                DriveSide::Right => assert_eq!((c0, c1), (left, building[2])),
                DriveSide::Left => assert_eq!(c0, building[0]),
            }
            assert_layout(&layout, &row);
        }
    }
}

/// The doors pack's row house (the new form) by coordinates, with its court at the right end.
#[test]
fn the_doors_pack_row_house_by_coordinates() {
    let row = doors_row();
    assert_eq!((row.entrances(), row.places()), (6, 6));
    let layout = RowLayout::make(&row, DriveSide::Right);
    // the origin: p = 2,000 + 18,390, q = 12,500 + 5,126
    assert_eq!(layout.need().origin, [20_390, 17_626]);
    // the doors: main, unit_1, unit_2, unit_3, unit_5, unit_6, 2.05 m behind the face
    let doors: Vec<[i64; 2]> = (0..6).map(|j| layout.door(j, &row)).collect();
    assert_eq!(
        doors,
        [23_780, 5_780, 11_780, 17_780, 29_780, 35_780].map(|a| [a, 14_551])
    );
    assert_eq!(layout.court(), [22_780, 3_750, 38_780, 12_500]);
    assert_eq!(layout.aisles(), 1);
    assert_eq!(layout.aisle(0), [27_780, 0, 33_780, 12_500]);
    assert_eq!(layout.driveway(0), ([30_780, 0], 6_000));
    let places: Vec<[i64; 4]> = (0..6).map(|i| layout.place(i).0).collect();
    assert_eq!(
        places,
        [
            [22_780, 8_750, 27_780, 11_250],
            [22_780, 6_250, 27_780, 8_750],
            [22_780, 3_750, 27_780, 6_250],
            [33_780, 8_750, 38_780, 11_250],
            [33_780, 6_250, 38_780, 8_750],
            [33_780, 3_750, 38_780, 6_250],
        ]
    );
    assert_eq!(layout.place_anchor(0), ([27_780, 10_000], -1));
    assert_eq!(layout.place_anchor(3), ([33_780, 10_000], 1));
    // the doors dealt from the court's end: place 0 the far right door, place 5 the far left
    let dealt: Vec<usize> = (0..6).map(|i| layout.dwelling_of(i, &row)).collect();
    assert_eq!(dealt, [5, 4, 0, 3, 2, 1]);
    assert_eq!(layout.front_path(), [5_180, 11_300, 38_780, 12_500]);
    let rects: Vec<([i64; 4], &str, bool)> = paving(&layout, &row)
        .iter()
        .map(|s| (s.rect, s.name, s.setback))
        .collect();
    assert_eq!(
        rects,
        [
            ([27_780, 0, 33_780, 3_750], "aisle", true),
            ([27_780, 3_750, 33_780, 11_300], "aisle pad", false),
            ([22_780, 3_750, 27_780, 11_300], "places", false),
            ([33_780, 3_750, 38_780, 11_300], "places", false),
            ([5_180, 11_300, 38_780, 12_500], "front path", false),
            ([23_180, 12_500, 24_380, 14_551], "porch", false),
            ([5_180, 12_500, 6_380, 14_551], "porch", false),
            ([11_180, 12_500, 12_380, 14_551], "porch", false),
            ([17_180, 12_500, 18_380, 14_551], "porch", false),
            ([29_180, 12_500, 30_380, 14_551], "porch", false),
            ([35_180, 12_500, 36_380, 14_551], "porch", false),
        ]
    );
    assert_eq!(
        layout.door_way(0, &row),
        [
            [23_780, 14_551],
            [23_780, 11_900],
            [30_780, 11_900],
            [30_780, 0]
        ]
    );
    assert_eq!(
        layout.door_way(1, &row),
        [
            [5_780, 14_551],
            [5_780, 11_900],
            [30_780, 11_900],
            [30_780, 0]
        ]
    );
    assert_eq!(
        layout.stop_way(0, &row),
        [
            [25_280, 10_000],
            [30_780, 10_000],
            [30_780, 11_900],
            [23_780, 11_900],
            [23_780, 14_551]
        ]
    );
    // the paving: 143.3 m2 of asphalt (22.5 of it the aisle's ramp), 40.3 + 14.8 of concrete
    let area = |name: &str| -> i64 {
        rects
            .iter()
            .filter(|r| r.1.starts_with(name))
            .map(|(r, ..)| (r[2] - r[0]) * (r[3] - r[1]) / 1_000)
            .sum()
    };
    assert_eq!(
        (
            area("aisle") + area("places"),
            area("front path"),
            area("porch")
        ),
        (143_300, 40_320, 14_766)
    );
    assert_eq!(std::mem::size_of::<RowLayout>(), 52);
}

/// An asset that states one entrance for several dwellings (the pack's row houses, the frozen
/// one): served, its one walk, the same court; every place's way ends at the main door.
#[test]
fn one_entrance_for_every_dwelling_is_served_with_its_one_walk() {
    let frozen = RowInputs::read(&entry(TEST_PACK, frozen_manifest())).expect("served");
    assert_eq!((frozen.entrances(), frozen.places()), (1, 6));
    let pack = pack_row("rowhouse_1");
    assert_eq!(
        (frozen.box_lo, frozen.box_hi, &*frozen.doors),
        (pack.box_lo, pack.box_hi, &*pack.doors)
    );
    for row in [frozen, pack_row("rowhouse_2")] {
        for end in [DriveSide::Right, DriveSide::Left] {
            let layout = RowLayout::make(&row, end);
            let door = layout.door(0, &row);
            for i in 0..layout.places() {
                assert_eq!(layout.dwelling_of(i, &row), 0);
                assert_eq!(layout.stop_way(i, &row)[4], door);
            }
            // the front path over the court and on to the one door
            let [c0, _, c1, _] = layout.court();
            let [p0, _, p1, _] = layout.front_path();
            assert_eq!((p0, p1), (c0.min(door[0] - 600), c1.max(door[0] + 600)));
            assert_layout(&layout, &row);
        }
    }
    // the shipped row house 1 on the right: its door stands over the court, the path the court's
    let layout = RowLayout::make(&pack_row("rowhouse_1"), DriveSide::Right);
    assert_eq!(layout.door(0, &pack_row("rowhouse_1")), [23_884, 14_515]);
    assert_eq!(layout.front_path(), [22_781, 11_300, 38_781, 12_500]);
    // row house 2: two columns of two places beside one aisle, flush with the row's right end
    let row = pack_row("rowhouse_2");
    let layout = RowLayout::make(&row, DriveSide::Right);
    assert_eq!(layout.court(), [17_381, 3_750, 33_381, 10_000]);
    assert_eq!(layout.aisle(0), [22_381, 0, 28_381, 10_000]);
    assert_eq!(layout.door(0, &row), [21_664, 10_313]);
    assert_eq!(layout.front_path(), [17_381, 8_800, 33_381, 10_000]);
    let layout = RowLayout::make(&row, DriveSide::Left);
    assert_eq!(layout.court(), [2_000, 3_750, 18_000, 10_000]);
    assert_eq!(layout.front_path(), [2_000, 8_800, 22_264, 10_000]);
}

/// Bar P13r1-2: every door of the doors pack's row house and the frozen one's door reached by a
/// way on paving that crosses none of the yard's walls (the wing walls between the dwellings'
/// porches, the frozen one's garden fences), with the court at either end.
#[test]
fn every_door_is_reached_by_a_way_that_crosses_no_wall() {
    for entry in [doors_entry(), entry(TEST_PACK, frozen_manifest())] {
        let row = RowInputs::read(&entry).expect("served");
        for end in [DriveSide::Right, DriveSide::Left] {
            let layout = RowLayout::make(&row, end);
            let walls = frame_walls(&entry, &layout);
            assert!(!walls.is_empty());
            assert_ways_reach_their_doors(&layout, &row, &walls);
        }
    }
}

/// Both ends of the court: the same `R`, the court flush with either end of the row, each end
/// taken on a plain plot by the drive side's hash for some key.
#[test]
fn the_court_stands_at_either_end_of_the_row() {
    let row = doors_row();
    let (right, left) = (
        RowLayout::make(&row, DriveSide::Right),
        RowLayout::make(&row, DriveSide::Left),
    );
    assert_eq!(right.need(), left.need());
    assert_eq!(left.court(), [2_000, 3_750, 18_000, 12_500]);
    assert_eq!(left.front_path(), [2_000, 11_300, 36_380, 12_500]);
    // dealt from the left end: place 0 the far left door
    let dealt: Vec<usize> = (0..6).map(|i| left.dwelling_of(i, &row)).collect();
    assert_eq!(dealt, [1, 2, 3, 0, 4, 5]);
    let (polygon, front) = joined(23_000);
    let mut seen = [false; 2];
    for key in 0..16 {
        let land = plot_row_on(
            &plot(&polygon, &front),
            key,
            0,
            &row,
            &mut RectScratch::default(),
        )
        .expect("the row house takes the plot");
        seen[land.layout.end() as usize] = true;
    }
    assert_eq!(seen, [true, true]);
}

#[test]
fn a_corner_puts_the_court_away_from_the_junction() {
    // the house tests' corner, larger: the side street along x = 0 (edge 4), the curb return
    // (edge 0) and the front street along y = 0 (edge 1), all frontage; R found first along the
    // side street, the junction at its high-t end: the court at R's right end, away from it
    let polygon: Vec<Point> = vec![
        [0, 6_000],
        [6_000, 0],
        [70_000, 0],
        [70_000, 60_000],
        [0, 60_000],
    ];
    let front = vec![true, true, false, false, true];
    let land = placed(&polygon, &front, &doors_row());
    assert_eq!(land.placed.rect.dir, [0, -54_000]);
    assert_eq!(land.layout.end(), DriveSide::Right);
    // the smaller row house 2 too (round P13u): the run turns round the corner, so its chord,
    // on which it stood before, is no frame; the side street's edge is the first long edge
    let land = placed(&polygon, &front, &pack_row("rowhouse_2"));
    assert_eq!(land.placed.rect.dir, [0, -54_000]);
}

#[test]
fn a_much_larger_plot_takes_r_centred_in_its_room() {
    let row = doors_row();
    let land = placed(&rectangle(120_000, 90_000), &street_first(4), &row);
    assert_eq!(land.placed.rect.along, (120_000 - 40_780) * 120_000 / 2);
}

#[test]
fn just_large_enough_and_one_millimetre_less() {
    for row in [pack_row("rowhouse_1"), pack_row("rowhouse_2"), doors_row()] {
        let (w, d) = row.recipe_size();
        let land = placed(&rectangle(w, d), &street_first(4), &row);
        assert_eq!(land.placed.rect.along, 0);
        // the building and the paving at least 2 m from either side line, one of them at it
        let layout = land.layout;
        let rects = paving(&layout, &row);
        let lo = (rects.iter().map(|s| s.rect[0]))
            .chain([layout.building()[0]])
            .min();
        let hi = (rects.iter().map(|s| s.rect[2]))
            .chain([layout.building()[2]])
            .max();
        assert_eq!((lo, hi), (Some(2_000), Some(w - 2_000)));
        for (w, d) in [(w - 1, d), (w, d - 1)] {
            assert_eq!(
                on(&rectangle(w, d), &street_first(4), &row),
                Err(RowRefusal::NoFit)
            );
        }
    }
}

#[test]
fn the_layout_is_made_again_from_its_saved_form_to_the_bit() {
    let row = doors_row();
    for (end, byte) in [(DriveSide::Right, 0), (DriveSide::Left, 1)] {
        let layout = RowLayout::make(&row, end);
        assert_eq!(layout.saved(), byte);
        assert_eq!(RowLayout::from_saved(byte, &row), Ok(layout));
    }
    // the ladder's forms (round P13r2): the run's step in bits 2 and 3, `R` 2 m deeper a step,
    // as wide, the box and the doors as much further back; the joined walk's bit is refused
    let first = RowLayout::make(&row, DriveSide::Right);
    for byte in [4, 5, 8, 9, 12, 13] {
        let layout = RowLayout::from_saved(byte, &row).expect("a form of the ladder");
        assert_eq!(layout.saved(), byte);
        let deeper = 2_000 * i64::from(byte >> 2);
        let (need, at) = (layout.need(), first.need());
        assert_eq!((need.width, need.depth), (at.width, at.depth + deeper));
        assert_eq!(layout.front_gap(), first.front_gap() + deeper);
        assert_eq!(layout.door(0, &row)[1], first.door(0, &row)[1] + deeper);
        assert_eq!(layout.court()[1], first.court()[1] + deeper);
    }
    for byte in [2, 3, 6, 15, 16, 0xFF] {
        assert_eq!(RowLayout::from_saved(byte, &row), Err(RowRefusal::BadSaved));
    }
    // on a plot: R from the saved site, the pose again
    let (polygon, front) = joined(23_000);
    let land = placed(&polygon, &front, &row);
    let again = RowLayout::from_saved(land.layout.saved(), &row).unwrap();
    assert_eq!(again, land.layout);
    let need = again.need();
    assert_eq!(land.placed.saved.rect(&need), land.placed.rect);
    assert_eq!(land.placed.saved.pose(&need), land.placed.pose);
}

#[test]
fn the_same_inputs_give_the_same_bytes() {
    let (polygon, front) = joined(24_000);
    for row in [doors_row(), pack_row("rowhouse_1"), pack_row("rowhouse_2")] {
        let (a, b) = (on(&polygon, &front, &row), on(&polygon, &front, &row));
        assert_eq!(a, b);
        let (sa, sb) = (
            a.unwrap().layout.to_site(&row),
            b.unwrap().layout.to_site(&row),
        );
        assert_eq!(format!("{sa:?}"), format!("{sb:?}"));
    }
}

/// Bar P13r1-3: the site in the manifest's types: anchors in the fixed order (the entrances as
/// the manifest states them, the car Driveway, the places), their sizes, every point inside the
/// lot, each stop way by its place's anchor index ending at its dwelling's entrance as authored,
/// each dwelling's way to the street from its entrance.
#[test]
fn to_site_gives_the_layout_in_the_manifests_types_inside_its_lot() {
    let manifest = doors_manifest();
    for (row, end) in [
        (doors_row(), DriveSide::Right),
        (doors_row(), DriveSide::Left),
        (pack_row("rowhouse_2"), DriveSide::Left),
    ] {
        let layout = RowLayout::make(&row, end);
        let RowSite {
            site,
            entrance_ways,
        } = layout.to_site(&row);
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
        let (e, m) = (row.entrances(), usize::from(row.places()));
        let mut types = vec![AnchorType::Entrance; e];
        types.push(AnchorType::Driveway);
        types.extend(std::iter::repeat_n(AnchorType::Parking, m));
        let got: Vec<AnchorType> = site.anchors.iter().map(|a| a.anchor_type).collect();
        assert_eq!(got, types);
        if e == 6 {
            // the entrances as the manifest states them, the main one first
            let names: Vec<&str> = site.anchors[..e].iter().map(|a| a.name.as_str()).collect();
            assert_eq!(
                names,
                ["main", "unit_1", "unit_2", "unit_3", "unit_5", "unit_6"]
            );
            for a in &site.anchors[..e] {
                let stated = (manifest.anchors.iter())
                    .find(|s| s.name == a.name)
                    .unwrap();
                assert_eq!(a.position, stated.position);
            }
        }
        for a in &site.anchors[e..] {
            assert!(inside([a.position[0], a.position[2]]));
            assert!(a.route_in.is_empty() && a.route_out.is_empty() && a.exit.is_none());
            match a.anchor_type {
                AnchorType::Driveway => {
                    assert_eq!(a.forward, [0.0, 0.0, -1.0]);
                    assert_eq!((a.name.as_str(), a.width_m), ("aisle", Some(6.0)));
                }
                AnchorType::Parking => {
                    assert_eq!((a.width_m, a.length_m), (Some(2.5), Some(5.0)));
                    assert_eq!(a.forward[2], 0.0, "square to the aisle");
                }
                _ => unreachable!(),
            }
        }
        for sf in &site.surfaces {
            assert!(sf.vertices.iter().all(|&p| inside(p)));
        }
        let door = |j: usize| {
            let p = site.anchors[j].position;
            [p[0], p[2]]
        };
        let way = site.door_way.as_ref().expect("a door way");
        assert_eq!(way[0], door(0));
        assert_eq!(
            *way.last().unwrap(),
            layout.local_m(layout.door_way(0, &row)[3])
        );
        assert_eq!(entrance_ways.len(), e - 1);
        for (j, (index, way)) in entrance_ways.iter().enumerate() {
            assert_eq!(*index as usize, j + 1);
            assert_eq!(way[0], door(j + 1));
            assert!(way.iter().all(|&p| inside(p)));
        }
        assert_eq!(site.stop_ways.len(), m);
        for (i, (index, way)) in site.stop_ways.iter().enumerate() {
            assert_eq!(*index as usize, e + 1 + i);
            // one door a building (round P13r2): every place's way ends at the main door
            assert_eq!(*way.last().unwrap(), door(0));
            assert!(way.iter().all(|&p| inside(p)));
            assert!(way.windows(2).all(|w| w[0] != w[1]));
            assert!(way.len() <= crate::assets::asset::validation::MAX_ROUTE_POINTS);
        }
    }
}

#[test]
fn a_row_houses_border_is_the_house_recipes() {
    let (polygon, front) = joined(23_000);
    let mut out = Vec::new();
    border_stretches(
        &polygon,
        &front,
        1,
        &[],
        &mut BorderScratch::default(),
        &mut out,
    );
    // two street rows 750 in, then the side, the two rear edges and the other side
    assert_eq!(out.len(), 6);
    assert_eq!(
        (out[0].from, out[0].to, out[0].street),
        ([0, 750], [23_000, 750], true)
    );
}

/// The refusals of the inputs, each on the doors pack's row house changed in one thing.
#[test]
fn the_entrances_the_recipe_does_not_serve_are_refused() {
    let read = |change: &dyn Fn(&mut AssetManifest)| {
        let mut manifest = doors_manifest();
        change(&mut manifest);
        RowInputs::read(&entry(DOORS_PACK, manifest)).map(|_| ())
    };
    let anchor = |m: &mut AssetManifest, name: &str| -> usize {
        (m.anchors.iter()).position(|a| a.name == name).unwrap()
    };
    assert_eq!(read(&|_| {}), Ok(()));
    // the main door turned to a side face
    assert_eq!(
        read(&|m| {
            let k = anchor(m, "main");
            m.anchors[k].forward = [1.0, 0.0, 0.0];
        }),
        Err(RowRefusal::SideDoor)
    );
    // a dwelling's door turned to a side face
    assert_eq!(
        read(&|m| {
            let k = anchor(m, "unit_3");
            m.anchors[k].forward = [-1.0, 0.0, 0.0];
        }),
        Err(RowRefusal::Entrance)
    );
    // more households than one aisle's two columns of five
    assert_eq!(
        read(&|m| m.building.as_mut().unwrap().household_capacity = Some(11)),
        Err(RowRefusal::Households)
    );
    // more entrances than households
    assert_eq!(
        read(&|m| m.building.as_mut().unwrap().household_capacity = Some(5)),
        Err(RowRefusal::Entrance)
    );
    // two doors under a walk's width apart
    assert_eq!(
        read(&|m| {
            let k = anchor(m, "unit_2");
            m.anchors[k].position[0] = -13.5;
        }),
        Err(RowRefusal::Entrance)
    );
    // a door a metre in front of the box's face (5.125)
    assert_eq!(
        read(&|m| {
            let k = anchor(m, "unit_5");
            m.anchors[k].position[2] = 6.2;
        }),
        Err(RowRefusal::Entrance)
    );
    // a door behind a wing wall: its walk crosses the wall
    assert_eq!(
        read(&|m| {
            let k = anchor(m, "unit_1");
            m.anchors[k].position[0] = -12.96;
        }),
        Err(RowRefusal::NoWalk)
    );
}

/// Round P13p's cases of the row-house recipe ([`super::super::paved`]): both row houses of the
/// pack (one entrance), the doors pack's (six entrances, its six back doors' paths, each stopped
/// by its garden's fence) and the frozen pack's, in every form a row takes (the court at either
/// end, every step of the run).
pub(in crate::simulation::parcels::plot) fn paved_forms(out: &mut Vec<super::super::paved::Paved>) {
    use super::super::PlotForm;
    let mut rows: Vec<(String, RowInputs)> = PACK
        .iter()
        .map(|r| (r.0.to_owned(), pack_row(r.0)))
        .collect();
    rows.push(("doors pack rowhouse_1".into(), doors_row()));
    let frozen = RowInputs::read(&entry(TEST_PACK, frozen_manifest())).expect("served");
    rows.push(("frozen rowhouse_1".into(), frozen));
    for (name, row) in &rows {
        for form in (0..PlotForm::COUNT).map(PlotForm::of_index) {
            let Some(layout) = RowLayout::of_form(row, form) else {
                continue;
            };
            let mut rects: Vec<[i64; 4]> = paving(&layout, row).iter().map(|s| s.rect).collect();
            let own = rects.len();
            let need = layout.need();
            let laid = rects.clone();
            (row.paths()).pave(need.origin, layout.building(), &laid, |r| rects.push(r), |_, _| {});
            out.push(super::super::paved::Paved {
                name: format!("{name} form {}", form.index()),
                rects,
                paths: own,
                building: layout.building(),
                need,
            });
        }
    }
}
