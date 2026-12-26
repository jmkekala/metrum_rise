// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the forecourt variant (`PARCEL-83`, `docs/parcels.md` section 21.4, "Forecourt
//! variant") on two gas stations made here from their models' facts: a village station with one
//! shop, a wash hall and two pump islands under a canopy, and a large one with four islands and
//! a charging lane. Their islands are further rings of the footprint, as an asset states them.
//! `parcel_slot/shop_tests.rs` stands both on parcels through the game's lot proof.

use super::super::door_paths::Blocked;
use super::super::inputs::crosses_open;
use super::super::paved::{self, Paved};
use super::super::{PlotForm, Walk};
use super::layout::SETBACK_RUN_MM;
use super::tests::{PACK, assert_proof_geometry, corridor, covered, overlaps, square};
use super::*;
use crate::assets::asset::Passage;
use crate::assets::{Anchor, AnchorType, AssetEntry, AssetManifest, AssetRegistry};
use crate::nodes::sim::core::street_scene::{
    DOORS_PACK, doors_entries, frozen_entries, test_pack_manifest,
};
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::parking::validation::ProofClass;

/// The pack the two stations are registered under.
pub(crate) const STATION_PACK: &str = "stations";
/// The village station's qualified id.
pub(crate) const VILLAGE: &str = "stations:building.commercial.station_village";
/// The large station's qualified id.
pub(crate) const LARGE: &str = "stations:building.commercial.station_large";

type Ring = Vec<[f32; 2]>;

fn rect_ring(x: [f32; 2], z: [f32; 2]) -> Ring {
    vec![[x[0], z[0]], [x[1], z[0]], [x[1], z[1]], [x[0], z[1]]]
}

// A passage of the facts: its mouth `[x, z]`, forward `[x, z]`, width, length, through.
fn passage(name: &str, at: [f32; 2], forward: [f32; 2], size: [f32; 2], through: bool) -> Passage {
    Passage {
        name: name.into(),
        position: [at[0], 0.0, at[1]],
        forward: [forward[0], 0.0, forward[1]],
        width_m: size[0],
        length_m: size[1],
        clear_height_m: 4.0,
        through,
    }
}

// The kiosk's manifest made a station: its part's half size (`x`, height, `z`), rings and
// passages, the doors `(type, name, [x, z], forward)` and the workers.
fn station(
    id: &str,
    half: [f32; 3],
    footprint: Vec<Ring>,
    passages: Vec<Passage>,
    doors: &[(AnchorType, &str, [f32; 2], [f32; 2])],
    workers: u32,
) -> AssetManifest {
    let mut manifest = test_pack_manifest("building.commercial.kiosk_1");
    manifest.asset_id = id.into();
    let building = manifest.building.as_mut().unwrap();
    building.economy_profile = None;
    building.worker_capacity = Some(workers);
    building.lot_width_cells = 5;
    building.lot_depth_cells = 5;
    let part = &mut manifest.mesh_parts[0];
    part.position = [0.0; 3];
    part.imported_bounds = Some([[-half[0], 0.0, -half[2]], half]);
    part.footprint = footprint;
    part.passages = passages;
    let main = manifest.anchors[0].clone();
    manifest.anchors = (doors.iter())
        .map(|&(anchor_type, name, at, forward)| Anchor {
            anchor_type,
            name: name.into(),
            position: [at[0], 0.0, at[1]],
            forward: [forward[0], 0.0, forward[1]],
            ..main.clone()
        })
        .collect();
    manifest
}

fn village() -> AssetManifest {
    let lane = |name, z, width| passage(name, [9.0, z], [-1.0, 0.0], [width, 18.0], true);
    let island = |z| rect_ring([-2.0, 6.0], z);
    let shop = [
        [-9.0, -13.25],
        [-3.0, -13.25],
        [-3.0, -11.25],
        [7.0, -11.25],
        [7.0, -3.25],
        [-9.0, -3.25],
    ];
    use AnchorType::{Entrance, ServiceDoor};
    station(
        "building.commercial.station_village",
        [9.0, 5.6, 13.25],
        vec![shop.to_vec(), island([2.75, 3.75]), island([9.75, 10.75])],
        vec![
            lane("lane_shop", 0.5, 4.5),
            lane("lane_middle", 6.75, 6.0),
            lane("lane_street", 12.0, 2.5),
            passage("wash_bay", [-6.0, 13.25], [0.0, -1.0], [3.0, 16.5], false),
        ],
        &[
            (Entrance, "main", [0.5, -3.25], [0.0, 1.0]),
            (ServiceDoor, "wc", [7.0, -8.0], [1.0, 0.0]),
            (ServiceDoor, "service", [5.0, -11.25], [0.0, -1.0]),
        ],
        3,
    )
}

fn large() -> AssetManifest {
    let lane = |name, z, width| passage(name, [13.5, z], [-1.0, 0.0], [width, 27.0], true);
    let mut rings = vec![rect_ring([-4.5, 13.5], [-15.0, -4.0])];
    for x in [[-3.0, 2.0], [6.0, 11.0]] {
        for z in [[3.55, 4.75], [11.25, 12.45]] {
            rings.push(rect_ring(x, z));
        }
    }
    use AnchorType::{Entrance, ServiceDoor};
    station(
        "building.commercial.station_large",
        [13.5, 5.8, 15.0],
        rings,
        vec![
            lane("lane_a", 0.8, 5.5),
            lane("lane_b", 8.0, 6.5),
            lane("lane_c", 13.725, 2.55),
            passage("charging", [-9.5, 15.0], [0.0, -1.0], [8.0, 24.6], false),
        ],
        &[
            (Entrance, "main", [4.5, -4.0], [0.0, 1.0]),
            (ServiceDoor, "service", [10.5, -15.0], [0.0, -1.0]),
        ],
        4,
    )
}

/// The village and the large station as registry entries. A shop is built only with an economy
/// profile, whose workers its places then count: no commercial one has the village station's three
/// before `ECON-48`, so a profile stands in here for its count alone.
pub(crate) fn station_entries() -> Vec<(String, AssetManifest, String)> {
    [
        (village(), "water_plant_basic"),
        (large(), "personal_service_small"),
    ]
    .map(|(mut manifest, profile)| {
        manifest.building.as_mut().unwrap().economy_profile = Some(profile.into());
        manifest.validate().expect("a valid manifest");
        (STATION_PACK.to_owned(), manifest, String::new())
    })
    .into()
}

fn entry(pack: &str, manifest: AssetManifest) -> AssetEntry {
    let id = manifest.qualified_id(pack);
    let mut registry = AssetRegistry::new();
    registry.register(pack, manifest, String::new());
    registry.get(&id).expect("registered").clone()
}

// The station's plots as the game makes them, its workers its manifest's.
fn plot_of(manifest: AssetManifest) -> Result<ShopPlot, ShopRefusal> {
    let workers = manifest.building.as_ref().unwrap().worker_capacity.unwrap();
    ShopPlot::read(&entry(STATION_PACK, manifest), workers)
}

fn stations() -> [(&'static str, ShopPlot); 2] {
    [("village", village()), ("large", large())].map(|(name, m)| (name, plot_of(m).unwrap()))
}

// Every form a station takes, with its layout.
fn forms(plot: &ShopPlot) -> impl Iterator<Item = (PlotForm, &ShopLayout)> {
    (0..PlotForm::COUNT)
        .map(PlotForm::of_index)
        .filter_map(|form| Some((form, plot.layout_of(form)?)))
}

fn pumps(plot: &ShopPlot) -> &[super::forecourt::PumpPlace] {
    &plot.inputs.forecourt.as_ref().expect("a forecourt").pumps
}

// The islands of `manifest` (every ring but the first) in the layout's frame.
fn islands(manifest: &AssetManifest, layout: &ShopLayout) -> Vec<[i64; 4]> {
    let mm = |v: f32| (f64::from(v) * 1000.0).round() as i64;
    (manifest.mesh_parts[0].footprint[1..].iter())
        .map(|r| layout.placed([mm(r[0][0]), -mm(r[2][1]), mm(r[1][0]), -mm(r[0][1])]))
        .collect()
}

// The layout's surfaces with the bays behind the door's line, as `to_site` lays them.
fn paving(plot: &ShopPlot, layout: &ShopLayout) -> Vec<ShopSurface> {
    let mut rects = Vec::new();
    layout.surfaces(&mut rects);
    let tails = &plot.inputs.forecourt.as_ref().unwrap().tails;
    rects.extend(tails.iter().map(|&tail| ShopSurface {
        rect: layout.placed(tail),
        material: crate::assets::SiteSurfaceMaterial::Asphalt,
        setback: false,
        name: "bay",
    }));
    rects
}

// The paths to the other doors in `R`'s frame, each door's verdict checked.
fn door_paths(plot: &ShopPlot, layout: &ShopLayout) -> Vec<[i64; 4]> {
    let mut rects = Vec::new();
    layout.surfaces(&mut rects);
    let own: Vec<_> = rects.iter().map(|s| s.rect).collect();
    let mut out = Vec::new();
    let each = |door: &super::super::door_paths::WalkedDoor, laid: Result<usize, Blocked>| {
        assert!(laid.is_ok_and(|n| n > 0), "{}: {laid:?}", door.name);
    };
    let need = layout.need();
    (plot.paths).pave(need.origin, layout.building(), &own, |r| out.push(r), each);
    out
}

/// T1: of the commercial assets of the frozen pack and the doors pack the two stations alone have
/// a forecourt, so every other one is read and laid out as before. A drafted station states no
/// pump island, so the recipe refuses it.
#[test]
fn only_the_stations_of_the_packs_have_a_forecourt() {
    let catalog = crate::simulation::economy::definitions::load_runtime_economy_catalog().unwrap();
    let mut read = 0;
    for (pack, manifest, _) in [frozen_entries().unwrap(), doors_entries().unwrap()].concat() {
        if !manifest.asset_id.starts_with("building.commercial") {
            continue;
        }
        let entry = entry(&pack, manifest);
        let workers = BuildingAllocator::worker_capacity_of(Some(&entry), &catalog).unwrap();
        let id = entry.manifest.asset_id.as_str();
        let forecourt = ShopInputs::read(&entry, workers).map(|shop| shop.forecourt.is_some());
        let want = match (id.contains("station"), pack.as_str()) {
            (true, DOORS_PACK) => Err(ShopRefusal::Forecourt),
            (station, _) => Ok(station),
        };
        assert_eq!(forecourt, want, "{pack}:{id}");
        read += 1;
    }
    assert_eq!(read, 20);
}

// What the design's table gives a station at the first rung, millimetres in `R`.
struct Table {
    size: (i64, i64),
    origin: [i64; 2],
    building: [i64; 4],
    door: [i64; 2],
    gates: [i64; 2],
    staff: &'static [[i64; 2]],
    // the middle line `b`, the place's ends along `a`, whether by the right gate
    pumps: &'static [(i64, [i64; 2], bool)],
}

const VILLAGE_TABLE: Table = Table {
    size: (39_000, 33_250),
    origin: [22_000, 17_000],
    building: [13_000, 3_750, 31_000, 30_250],
    door: [22_500, 20_250],
    gates: [10_000, 34_000],
    staff: &[[16_500, 19_000], [14_000, 16_500], [11_500, 14_000]],
    pumps: &[
        (5_000, [21_500, 26_500], true),
        (8_500, [21_500, 26_500], true),
        (12_000, [21_500, 26_500], true),
        (15_500, [21_500, 26_500], true),
    ],
};

const LARGE_TABLE: Table = Table {
    size: (48_000, 36_750),
    origin: [26_500, 18_750],
    building: [13_000, 3_750, 40_000, 33_750],
    door: [31_000, 22_750],
    gates: [10_000, 43_000],
    staff: &[
        [19_000, 21_500],
        [16_500, 19_000],
        [14_000, 16_500],
        [11_500, 14_000],
    ],
    pumps: &[
        (5_050, [32_500, 37_500], true),
        (5_050, [23_500, 28_500], false),
        (8_750, [32_500, 37_500], true),
        (8_750, [23_500, 28_500], false),
        (12_750, [32_500, 37_500], true),
        (12_750, [23_500, 28_500], false),
        (16_450, [32_500, 37_500], true),
        (16_450, [23_500, 28_500], false),
    ],
};

/// T2: both stations equal the design's table to the millimetre on the first rung, and on the
/// last 6 m further from the street; the site's anchors are the entrance, the gates `out` and
/// `in`, the staff's places and the pumps', in that order.
#[test]
fn the_stations_by_coordinates() {
    for ((name, plot), table) in stations().iter().zip([VILLAGE_TABLE, LARGE_TABLE]) {
        for (step, deeper) in [(0u8, 0i64), (3, 6_000)] {
            let form = PlotForm::new(super::super::DriveSide::Right, Walk::Own, step);
            let layout = plot.layout_of(form).unwrap();
            let need = layout.need();
            assert_eq!(
                (need.width, need.depth),
                (table.size.0, table.size.1 + deeper),
                "{name}"
            );
            assert_eq!(
                need.origin,
                [table.origin[0], table.origin[1] + deeper],
                "{name}"
            );
            let [k0, l0, k1, l1] = table.building;
            assert_eq!(
                layout.building(),
                [k0, l0 + deeper, k1, l1 + deeper],
                "{name}"
            );
            assert_eq!(
                layout.door(),
                [table.door[0], table.door[1] + deeper],
                "{name}"
            );
            assert_eq!(layout.driveway(0), ([table.gates[0], 0], 6_000), "{name}");
            assert_eq!(
                layout.right_driveway(),
                Some(([table.gates[1], 0], 6_000)),
                "{name}"
            );
            assert_eq!(usize::from(layout.places()), table.staff.len(), "{name}");
            for (i, b) in table.staff.iter().enumerate() {
                let want = [2_000, b[0] + deeper, 7_000, b[1] + deeper];
                assert_eq!(layout.place(i as u8), (want, 0), "{name} place {i}");
            }
            let found: Vec<_> = pumps(plot)
                .iter()
                .map(|p| (layout.placed(p.rect), p.right_gate))
                .collect();
            let want: Vec<_> = (table.pumps.iter())
                .map(|&(line, [a0, a1], right)| {
                    (
                        [a0, line + deeper - 1_250, a1, line + deeper + 1_250],
                        right,
                    )
                })
                .collect();
            assert_eq!(found, want, "{name}");
            check_site_anchors(name, plot, form, table.gates, &want);
        }
    }
    // the large station's charging lane runs on behind the door's line
    let [_, (_, large)] = &stations();
    let bays: Vec<_> = (paving(large, large.layout())
        .iter()
        .filter(|s| s.name == "bay"))
    .map(|s| s.rect)
    .collect();
    assert_eq!(bays, [[13_000, 22_750, 21_000, 28_350]]);
}

// The site's anchors in their order, each at its point in the asset's metres; each pump place's
// route from its gate and each stop way under its anchor's index.
fn check_site_anchors(
    name: &str,
    plot: &ShopPlot,
    form: PlotForm,
    gates: [i64; 2],
    pumps: &[([i64; 4], bool)],
) {
    let (layout, site) = (plot.layout_of(form).unwrap(), plot.site_of(form).unwrap());
    let at = |p: [i64; 2]| layout.local_m(p);
    let of = |a: &Anchor| [a.position[0], a.position[2]];
    let m = usize::from(layout.places());
    let a = &site.anchors;
    assert_eq!(a.len(), 3 + m + pumps.len(), "{name}");
    assert_eq!(a[0].anchor_type, AnchorType::Entrance);
    for (anchor, (label, gate)) in a[1..3].iter().zip([("out", gates[0]), ("in", gates[1])]) {
        assert_eq!(
            (anchor.anchor_type, anchor.name.as_str()),
            (AnchorType::Driveway, label)
        );
        assert_eq!((of(anchor), anchor.width_m), (at([gate, 0]), Some(6.0)));
    }
    assert!(a[3..].iter().all(|p| p.anchor_type == AnchorType::Parking));
    assert!(
        a[3..3 + m].iter().all(|p| p.route_in.is_empty()),
        "the court's automatic route"
    );
    for (anchor, &([a0, b0, a1, b1], right)) in a[3 + m..].iter().zip(pumps) {
        let line = (b0 + b1) / 2;
        assert_eq!(
            of(anchor),
            at([if right { a1 } else { a0 }, line]),
            "{name}"
        );
        // the asset's x runs along the street as `a` does
        assert_eq!(
            anchor.forward,
            [if right { -1.0 } else { 1.0 }, 0.0, 0.0],
            "{name}"
        );
        assert_eq!(
            anchor.route_in,
            [at([gates[usize::from(right)], line])],
            "{name}"
        );
    }
    let indices: Vec<u32> = site.stop_ways.iter().map(|(i, _)| *i).collect();
    assert_eq!(indices, (3..a.len() as u32).collect::<Vec<_>>(), "{name}");
}

/// T3: on every rung no two surfaces overlap; every pad surface starts at the setback run or
/// further in and keeps 2 m of `R`'s sides and back; the whole, with the paths to the other
/// doors, is one paved area without a narrow strip of ground (`paved`); every place lies on it,
/// with every corridor and turning square of the way to it, clear of the walls, the islands and
/// the other places; and no path to a door lies on an island or a place.
#[test]
fn a_forecourt_is_one_paved_area_that_holds_every_way() {
    for ((name, plot), manifest) in stations().iter().zip([village(), large()]) {
        for (form, layout) in forms(plot) {
            let name = format!("{name} {form:?}");
            let need = layout.need();
            let surfaces = paving(plot, layout);
            for (k, s) in surfaces.iter().enumerate() {
                let [a0, b0, a1, b1] = s.rect;
                if s.setback {
                    assert_eq!((b0, b1), (0, layout.run()), "{name} {}", s.name);
                } else {
                    let inside =
                        a0 >= 2_000 && a1 <= need.width - 2_000 && b1 <= need.depth - 2_000;
                    assert!(
                        inside && b0 >= layout.run(),
                        "{name} {} {:?}",
                        s.name,
                        s.rect
                    );
                }
                for t in &surfaces[k + 1..] {
                    assert!(
                        !overlaps(s.rect, t.rect),
                        "{name}: {} on {}",
                        s.name,
                        t.name
                    );
                }
            }
            assert!(layout.run() >= SETBACK_RUN_MM);
            let own: Vec<[i64; 4]> = surfaces.iter().map(|s| s.rect).collect();
            let paths = door_paths(plot, layout);
            let case = Paved {
                name: name.clone(),
                rects: [own.clone(), paths.clone()].concat(),
                paths: own.len(),
                building: layout.building(),
                need,
            };
            assert_eq!(
                paved::faults(&case, &mut Vec::new()),
                Vec::<String>::new(),
                "{name}"
            );
            // the court's places, through its own gate
            assert_proof_geometry(layout);
            // the pumps', each by its own route
            let blocks = islands(&manifest, layout);
            let staff = (0..layout.places()).map(|i| layout.place(i).0);
            let places: Vec<[i64; 4]> = staff
                .chain(pumps(plot).iter().map(|p| layout.placed(p.rect)))
                .collect();
            for r in &paths {
                assert!(
                    !blocks.iter().chain(&places).any(|&b| overlaps(*r, b)),
                    "{name}: path {r:?}"
                );
            }
            let shop = layout.placed(shop_box(&manifest));
            let car = ProofClass::Car.proof();
            let mm = |v: f32| f64::from(v) * 1000.0;
            for (k, pump) in pumps(plot).iter().enumerate() {
                let own_place = usize::from(layout.places()) + k;
                let place = places[own_place];
                let bend = layout.pump_route_in(pump);
                let middle = [(place[0] + place[2]) / 2, (place[1] + place[3]) / 2];
                let leg = |p, q| corridor(p, q, mm(car.body_width), mm(car.body_length) / 2.0);
                for r in [
                    place,
                    leg([bend[0], -1], bend),
                    square(bend, mm(car.turn_envelope)),
                    leg(bend, middle),
                ] {
                    let r = [r[0], r[1].max(0), r[2], r[3]];
                    assert!(covered(r, &own), "{name} pump {k}: {r:?} leaves the paving");
                    assert!(
                        !blocks.iter().chain([&shop]).any(|&b| overlaps(r, b)),
                        "{name} pump {k}: {r:?}"
                    );
                    let other = (places.iter().enumerate())
                        .find(|&(i, &p)| i != own_place && overlaps(r, p));
                    assert_eq!(other, None, "{name} pump {k}: {r:?}");
                }
            }
        }
    }
}

// The box of the first ring, the shop's walls, in the need's frame.
fn shop_box(manifest: &AssetManifest) -> [i64; 4] {
    let mm = |v: f32| (f64::from(v) * 1000.0).round() as i64;
    let ring = &manifest.mesh_parts[0].footprint[0];
    ring.iter()
        .fold([i64::MAX, i64::MAX, i64::MIN, i64::MIN], |r, p| {
            let (a, b) = (mm(p[0]), -mm(p[1]));
            [r[0].min(a), r[1].min(b), r[2].max(a), r[3].max(b)]
        })
}

fn length(way: &[[i64; 2]]) -> f64 {
    way.windows(2)
        .map(|l| ((l[1][0] - l[0][0]) as f64).hypot((l[1][1] - l[0][1]) as f64))
        .sum()
}

/// T4: every staff place is nearer the door on foot than every place at the pumps (the design's
/// 25.5 against 31.3 m and 36.5 against 43.3 m), so the shift takes the staff's; and no way
/// enters an island.
#[test]
fn the_staff_walk_less_than_the_drivers_and_nobody_crosses_an_island() {
    let mut found = Vec::new();
    for ((name, plot), manifest) in stations().iter().zip([village(), large()]) {
        for (form, layout) in forms(plot) {
            let staff: Vec<_> = (0..layout.places()).map(|i| layout.stop_way(i)).collect();
            let at_pumps: Vec<_> = pumps(plot)
                .iter()
                .map(|p| layout.pump_stop_way(p))
                .collect();
            let most = staff.iter().map(|w| length(w)).fold(0.0, f64::max);
            let least = at_pumps
                .iter()
                .map(|w| length(w))
                .fold(f64::INFINITY, f64::min);
            assert!(most < least, "{name} {form:?}: {most} against {least}");
            found.push((most, least));
            let blocks = islands(&manifest, layout);
            let door = layout.door_way();
            let ways = staff
                .iter()
                .chain(&at_pumps)
                .map(|w| w.as_slice())
                .chain([door.as_slice()]);
            for leg in ways.flat_map(|way| way.windows(2)) {
                assert!(
                    !blocks.iter().any(|&b| crosses_open(leg[0], leg[1], b)),
                    "{name}: {leg:?}"
                );
            }
        }
    }
    let first = [found[0], found[4]];
    assert_eq!(first, [(25_500.0, 31_250.0), (36_500.0, 43_300.0)]);
}

/// T5: a station takes the four forms of its own gates, and its layout made again from each
/// one's byte equals it; every other byte is refused, the one gate's among them.
#[test]
fn a_station_comes_back_from_its_byte() {
    for (name, plot) in stations() {
        let taken: Vec<u8> = (0..=u8::MAX)
            .filter(|&byte| match ShopLayout::from_saved(byte, &plot.inputs) {
                Ok(layout) => {
                    let form = PlotForm::from_byte(byte).unwrap();
                    assert_eq!(Some(&layout), plot.layout_of(form), "{name} {byte}");
                    assert_eq!(layout.saved(), byte, "{name}");
                    true
                }
                Err(_) => false,
            })
            .collect();
        assert_eq!(taken, [0, 4, 8, 12], "{name}");
    }
}

/// T6: each condition of a forecourt refused alone.
#[test]
fn a_forecourt_the_recipe_does_not_serve_is_refused() {
    let refused = |what: &str, want: ShopRefusal, edit: &dyn Fn(&mut AssetManifest)| {
        let mut manifest = village();
        edit(&mut manifest);
        assert_eq!(plot_of(manifest).map(|_| ()), Err(want), "{what}");
    };
    fn part(m: &mut AssetManifest) -> &mut crate::assets::MeshPart {
        &mut m.mesh_parts[0]
    }
    fn workers(m: &mut AssetManifest, n: u32) {
        m.building.as_mut().unwrap().worker_capacity = Some(n);
    }
    use ShopRefusal::{Forecourt, LoadingDoor, NoWalk};
    refused("lanes two ways", Forecourt, &|m| {
        let lane = &mut part(m).passages[1];
        (lane.position[0], lane.forward[0]) = (-9.0, 1.0);
    });
    refused("a lane short of the box", Forecourt, &|m| {
        part(m).passages[0].length_m = 17.0
    });
    refused("two lanes on each other", Forecourt, &|m| {
        part(m).passages[1].width_m = 9.0
    });
    refused("a lane on the front path", Forecourt, &|m| {
        part(m).passages[0].width_m = 7.0
    });
    refused("no island", Forecourt, &|m| part(m).footprint.truncate(1));
    refused("six workers", Forecourt, &|m| workers(m, 6));
    refused("a loading door", LoadingDoor, &|m| {
        let mut door = m.anchors[0].clone();
        door.anchor_type = AnchorType::LoadingDoor;
        door.name = "wash".into();
        (door.position, door.width_m) = ([-6.0, 0.0, -3.25], Some(3.0));
        m.anchors.push(door);
    });
    refused("a wall in the front path", NoWalk, &|m| {
        part(m)
            .footprint
            .push(rect_ring([-6.0, -5.0], [-3.0, -2.5]));
    });
    let mut five = village();
    workers(&mut five, 5);
    assert_eq!(plot_of(five).unwrap().layout().places(), 5);
}

/// The islands' rule by coordinates: islands between the two nearest the gates take no place;
/// two islands too near each other for two places take the right gate's; one at the box's end,
/// whose place would stand in the gate's lane, takes none.
#[test]
fn only_the_islands_nearest_the_gates_take_a_place() {
    let taken = |spans: &[[f32; 2]]| {
        let mut manifest = village();
        let rings = &mut manifest.mesh_parts[0].footprint;
        rings.truncate(1);
        rings.extend(spans.iter().map(|&x| rect_ring(x, [9.75, 10.75])));
        plot_of(manifest).map(|plot| {
            // the middle lane's and the street lane's, alike
            let all: Vec<_> = pumps(&plot)
                .iter()
                .map(|p| (p.rect[0], p.right_gate))
                .collect();
            let half = all.len() / 2;
            assert_eq!(all[..half], all[half..]);
            all[..half].to_vec()
        })
    };
    let three = taken(&[[-8.5, -4.5], [-2.0, 2.0], [4.5, 8.5]]);
    assert_eq!(three, Ok(vec![(4_000, true), (-9_000, false)]));
    assert_eq!(taken(&[[-1.0, 1.0], [2.0, 4.0]]), Ok(vec![(500, true)]));
    assert_eq!(taken(&[[-2.0, 2.0], [7.0, 9.0]]), Ok(vec![(-2_500, true)]));
    assert_eq!(taken(&[[7.0, 9.0]]), Err(ShopRefusal::Forecourt));
}

/// A model turned about its street axis: the lanes' mouth at the left end, so the left gate is
/// `in`; the same rectangle, and places by the same rule.
#[test]
fn lanes_the_other_way_change_the_gates_names_alone() {
    let mut manifest = village();
    for lane in &mut manifest.mesh_parts[0].passages[..3] {
        (lane.position[0], lane.forward[0]) = (-9.0, 1.0);
    }
    let (turned, [(_, plot), _]) = (plot_of(manifest).unwrap(), stations());
    assert_eq!(turned.layout(), plot.layout());
    let names = |p: &ShopPlot| [1, 2].map(|i| p.site().anchors[i].name.clone());
    assert_eq!(
        (names(&turned), names(&plot)),
        (
            ["in", "out"].map(String::from),
            ["out", "in"].map(String::from)
        )
    );
    let paving = |p: &ShopPlot| format!("{:?}", p.site().surfaces);
    assert_eq!(paving(&turned), paving(&plot));
}

/// The record of the stations' fits beside the grocery's (`docs/parcels.md` section 21.13's
/// measure, `price.rs`): on the test blocks and the benchmark city's, cut by the shops' profile
/// in force, the free parcels and joined plots that hold each recipe rectangle.
///
/// `PARCEL_BLOCKS_CITY=$ARTIFACTS/city30k.roads $TEST_BINARY simulation::parcels::plot::shops::forecourt_tests::station_fit_record --exact --ignored --nocapture`
#[test]
#[ignore = "PARCEL-83 record on the benchmark city's roads (PARCEL_BLOCKS_CITY)"]
fn station_fit_record() {
    use crate::simulation::parcels::land_use::ProfileName;
    let grocery = PACK.iter().find(|row| row.0 == "grocery_store_1").unwrap();
    let grocery = ShopInputs::of(grocery.1, grocery.2, grocery.3, grocery.4, grocery.5);
    let shops: Vec<_> = stations()
        .into_iter()
        .map(|(name, plot)| (name, plot.inputs))
        .chain([("grocery", grocery)])
        .map(|(name, inputs)| super::price::PackShop {
            id: name.into(),
            authored: ShopLayout::make(&inputs).need(),
            inputs,
        })
        .collect();
    super::price::print_fits("PARCEL-83", &ProfileName::Shops.in_force(), &shops);
}
