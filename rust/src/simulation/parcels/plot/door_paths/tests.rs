// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the path to every walked door (`PARCEL-13` round P13m): the rule by coordinates on
//! a box, every Kuopio house's service door (read from the pack copy with every door of its
//! model's facts) in all sixteen forms, and the plot's paving one connected set.

use super::super::inputs::crosses_open;
use super::super::rows::{RowInputs, RowLayout};
use super::super::shops::{ShopPlot, ShopSurface};
use super::super::tests::PACK;
use super::super::{DoorFace, DriveSide, HouseInputs, PlotForm, PlotLayout};
use super::*;
use crate::assets::{AnchorType, AssetEntry, AssetRegistry};
use crate::nodes::sim::core::street_scene::doors_entries;
use crate::simulation::buildings::allocator::BuildingAllocator;

/// The service door of each Kuopio house (`PACK`'s order), as the pack copy of round P13m states
/// it from the model's facts: the door's point in the need's frame from the asset's origin,
/// millimetres, and its face.
pub(in crate::simulation::parcels::plot) const DOORS: [(&str, [i64; 2], Face); 20] = {
    use Face::{Back as B, Front as F, Left as L, Right as R};
    [
        ("house_1", [105, 10260], B),
        ("house_1_left", [7010, 150], R),
        ("house_1_left_level_2", [7010, 150], R),
        ("house_1_level_2", [589, 9483], B),
        ("house_1_right", [-7010, 2550], L),
        ("house_1_right_level_2", [-7010, 2550], L),
        ("house_2", [1562, 10260], B),
        ("house_2_level_2", [1508, 10260], B),
        ("house_3", [1464, 10260], B),
        ("house_3_left", [7010, -150], R),
        ("house_3_left_level_2", [7010, -150], R),
        ("house_3_level_2", [1372, 9598], B),
        ("house_3_right", [-7010, 2850], L),
        ("house_3_right_level_2", [-7010, 2850], L),
        ("house_4", [3641, 11260], B),
        ("house_4_left", [-500, -2260], F),
        ("house_4_left_level_2", [-500, -2260], F),
        ("house_4_level_2", [4129, 10553], B),
        ("house_4_right", [500, 6700], B),
        ("house_4_right_level_2", [500, 6700], B),
    ]
};

fn door(name: &str, point: [i64; 2], face: Face) -> WalkedDoor {
    WalkedDoor {
        name: name.into(),
        point,
        face,
    }
}

fn overlaps(r: [i64; 4], s: [i64; 4]) -> bool {
    r[0].max(s[0]) < r[2].min(s[2]) && r[1].max(s[1]) < r[3].min(s[3])
}

fn holds(r: [i64; 4], p: [i64; 2]) -> bool {
    r[0] <= p[0] && p[0] <= r[2] && r[1] <= p[1] && p[1] <= r[3]
}

/// How many sets rectangles form, connected by shared edge length (not a touching corner), in
/// integers. O(n²).
pub(crate) fn components(rects: &[[i64; 4]]) -> usize {
    let mut seen = vec![false; rects.len()];
    let mut count = 0;
    for first in 0..rects.len() {
        if seen[first] {
            continue;
        }
        count += 1;
        seen[first] = true;
        let mut stack = vec![first];
        while let Some(i) = stack.pop() {
            for j in 0..rects.len() {
                let joined = shared_edge(rects[i], rects[j]) > 0 || overlaps(rects[i], rects[j]);
                if !seen[j] && joined {
                    seen[j] = true;
                    stack.push(j);
                }
            }
        }
    }
    count
}

fn connected(rects: &[[i64; 4]]) -> bool {
    components(rects) <= 1
}

// The point just outside the box in front of the door's foot, the middle of the ring's width:
// where a path to the door must be.
fn outside(building: [i64; 4], [a, b]: [i64; 2], face: Face) -> [i64; 2] {
    let [k0, b0, k1, b1] = building;
    let h = PATH_WIDTH_MM / 2;
    match face {
        Face::Front => [a.clamp(k0, k1), b0 - h],
        Face::Back => [a.clamp(k0, k1), b1 + h],
        Face::Right => [k1 + h, b.clamp(b0, b1)],
        Face::Left => [k0 - h, b.clamp(b0, b1)],
    }
}

/// The rule by coordinates on a 10 by 12 m box with a court across its front: a back door's
/// path goes round the nearer corner to the court, each rectangle on the ring, joined to the
/// next and to the court by a whole edge; a door whose cell meets the court has none; a wall
/// ring across the way stops a door, naming the ring.
#[test]
fn a_back_door_is_paved_round_the_nearer_corner() {
    let building = [2_000, 6_000, 12_000, 18_000];
    let court = [2_000, 3_750, 9_000, 6_000];
    // a back door near the right end: the right way is shorter
    let paths = DoorPaths::of(vec![door("back", [10_500, 18_000], Face::Back)]);
    let mut out = Vec::new();
    let mut done = Vec::new();
    paths.pave(
        [0, 0],
        building,
        &[court],
        |r| out.push(r),
        |d, r| done.push((d.name.clone(), r)),
    );
    assert_eq!(done, [("back".to_owned(), Ok(3))]);
    // round the right corner and along the right face to the court's end, 18.3 m against the
    // left way's 22.3 m; each corner joined to the side before it along the way
    assert_eq!(
        out,
        [
            [9_000, 4_800, 13_200, 6_000],
            [12_000, 6_000, 13_200, 19_200],
            [9_900, 18_000, 12_000, 19_200],
        ]
    );
    let mut all = out.clone();
    all.push(court);
    assert!(connected(&all));
    for r in &out {
        assert!(!overlaps(*r, building) && !overlaps(*r, court), "{r:?}");
    }
    // a front door on the court: reached, nothing laid
    let paths = DoorPaths::of(vec![door("front", [5_000, 6_000], Face::Front)]);
    let mut out = Vec::new();
    paths.pave(
        [0, 0],
        building,
        &[court],
        |r| out.push(r),
        |_, r| assert_eq!(r, Ok(0)),
    );
    assert!(out.is_empty());
    // a back door 1 m inside the face: its porch, then the ring
    let paths = DoorPaths::of(vec![door("back", [3_000, 17_000], Face::Back)]);
    let mut out = Vec::new();
    paths.pave([0, 0], building, &[court], |r| out.push(r), |_, _| {});
    assert_eq!(out[0], [2_400, 17_000, 3_600, 18_000]);
    // a fence ring behind the box across the door's way: no path, no porch, the ring named
    let mut paths = DoorPaths::of(vec![door("back", [10_500, 18_000], Face::Back)]);
    paths.rings = vec![
        vec![
            [2_000, 6_000],
            [12_000, 6_000],
            [12_000, 18_000],
            [2_000, 18_000],
        ],
        vec![
            [9_000, 18_500],
            [12_000, 18_500],
            [12_000, 18_600],
            [9_000, 18_600],
        ],
    ];
    let mut out = Vec::new();
    paths.pave(
        [0, 0],
        building,
        &[court],
        |r| out.push(r),
        |_, r| assert_eq!(r, Err(Blocked { ring: 1 })),
    );
    assert!(out.is_empty());
}

/// Paving met in a corner square that it spans across one axis: the square's free part is laid,
/// so the path meets the paving along a whole edge and leaves no notch of ground.
#[test]
fn a_path_fills_the_corner_up_to_the_paving() {
    let building = [2_000, 6_000, 12_000, 18_000];
    // a front path reaching 0.5 m past the box's left end, across the front
    let front = [1_500, 4_800, 12_000, 6_000];
    let paths = DoorPaths::of(vec![door("side", [2_000, 12_000], Face::Left)]);
    let mut out = Vec::new();
    paths.pave([0, 0], building, &[front], |r| out.push(r), |_, _| {});
    assert_eq!(
        out,
        [[800, 6_000, 2_000, 12_600], [800, 4_800, 1_500, 6_000]]
    );
    assert_eq!(shared_edge(out[1], front), 1_200);
    assert!(connected(&[out[0], out[1], front]));
}

/// Bar P13m-1 for every Kuopio house by coordinates: in all sixteen forms its service door has
/// paving (a path, or the paving it already stands on), every path rectangle inside `R`, clear
/// of the building box but for the door's porch, of the places and of the other paving, and the
/// plot's paving one connected set by shared edges. Prints which way each path takes.
#[test]
fn every_house_has_a_path_to_its_service_door_in_every_form() {
    let mut summary = Vec::new();
    for (row, (name, point, face)) in PACK.iter().zip(DOORS) {
        assert_eq!(row.0, name);
        let mut house = HouseInputs::of([0, 1], row.1, row.2, row.3, row.4, 1);
        house.paths = DoorPaths::of(vec![door("back", point, face)]);
        // the forms the house takes: a side door fixes its drive's side (21.3 step 2, rule i)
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
            let need = layout.need();
            let building = layout.building();
            let at = [need.origin[0] + point[0], need.origin[1] + point[1]];
            let target = outside(building, at, face);
            let paths: Vec<[i64; 4]> = rects[own..].iter().map(|s| s.rect).collect();
            assert!(
                rects
                    .iter()
                    .any(|s| holds(s.rect, target) || holds(s.rect, at)),
                "{name} {form:?}: no paving at the door"
            );
            for (k, r) in paths.iter().enumerate() {
                assert!(r[0] >= 0 && r[1] >= 0 && r[2] <= need.width && r[3] <= need.depth);
                if overlaps(*r, building) {
                    // the porch: from the door straight to the face, inside the box
                    assert!(k == 0 && holds(*r, at), "{name} {form:?}: {r:?} in the box");
                }
                for p in 0..layout.places() {
                    assert!(
                        !overlaps(*r, layout.place(p)),
                        "{name} {form:?}: on a place"
                    );
                }
                for s in &rects[..own] {
                    assert!(
                        !overlaps(*r, s.rect),
                        "{name} {form:?}: {r:?} on {}",
                        s.name
                    );
                }
            }
            let all: Vec<[i64; 4]> = rects.iter().map(|s| s.rect).collect();
            assert!(
                connected(&all),
                "{name} {form:?}: the paving is not one piece: {all:?}"
            );
            if form.index() < 2 {
                summary.push((name, form.index(), paths.len()));
            }
        }
    }
    eprintln!("P13M house paths (house, form, rectangles): {summary:?}");
}

/// A house of one door: no path, its surfaces as before, to the bit.
#[test]
fn a_house_of_one_door_lays_no_path() {
    for row in PACK {
        let house = HouseInputs::of([0, 1], row.1, row.2, row.3, row.4, 1);
        assert!(house.paths.is_empty());
        for form in (0..PlotForm::COUNT).map(PlotForm::of_index) {
            let layout = PlotLayout::make(&house, form);
            let (mut a, mut b) = (Vec::new(), Vec::new());
            layout.surfaces(&mut a);
            layout.surfaces(&mut b);
            layout.door_paths(&house, &mut b);
            assert_eq!(a, b);
        }
    }
}

// The doors pack's assets as the game registers them (their walls made).
fn doors_pack() -> Vec<AssetEntry> {
    let mut registry = AssetRegistry::new();
    let mut ids = Vec::new();
    for (pack, manifest, dir) in doors_entries().expect("the doors pack") {
        ids.push(manifest.qualified_id(&pack));
        registry.register(&pack, manifest, dir);
    }
    ids.iter()
        .map(|id| registry.get(id).expect("registered").clone())
        .collect()
}

// Each door's name and the rule's answer for it.
type Answers = Vec<(String, Result<usize, Blocked>)>;

// A layout's rectangles with the paths `paths` lays, and each door's answer.
fn with_paths(
    paths: &DoorPaths,
    origin: [i64; 2],
    building: [i64; 4],
    own: &[[i64; 4]],
) -> (Vec<[i64; 4]>, Answers) {
    let mut rects = own.to_vec();
    let mut done = Vec::new();
    paths.pave(
        origin,
        building,
        own,
        |r| rects.push(r),
        |d, r| done.push((d.name.clone(), r)),
    );
    (rects, done)
}

/// Bar P13m-1 for shops, with the model's walls (the doors pack, drafted from the frozen
/// models' facts: the kiosk's, barber's, pharmacy's and grocery's staff doors): in every form
/// each service door has its path, inside `R`, clear of the box but for its porch and of the
/// other paving, and the paths add no separate piece of paving: the plot's pieces by shared
/// edges are as many as before them, one in every form since round P13p's lane joint (the
/// grocery's own-gate forms were two before it).
#[test]
fn every_shop_of_the_doors_pack_has_a_path_to_each_service_door() {
    let catalog = crate::simulation::economy::definitions::load_runtime_economy_catalog().unwrap();
    for entry in doors_pack() {
        let id = entry.manifest.asset_id.clone();
        // the drafted stations state no pump island and are refused (`forecourt_tests`)
        if !id.starts_with("building.commercial") || id.contains("station") {
            continue;
        }
        let workers = BuildingAllocator::staff_places_of(Some(&entry), &catalog).unwrap();
        let plot = ShopPlot::read(&entry, workers).unwrap_or_else(|why| panic!("{id}: {why:?}"));
        let stated = (entry.manifest.anchors.iter())
            .filter(|a| a.anchor_type == AnchorType::ServiceDoor)
            .count();
        assert!(stated > 0 && plot.paths.doors().len() == stated, "{id}");
        for form in (0..PlotForm::COUNT).map(PlotForm::of_index) {
            let Some(layout) = plot.layout_of(form) else {
                continue;
            };
            let mut own: Vec<ShopSurface> = Vec::new();
            layout.surfaces(&mut own);
            layout.lane_joint(&mut own);
            let own: Vec<[i64; 4]> = own.iter().map(|s| s.rect).collect();
            let need = layout.need();
            let building = layout.building();
            let (rects, done) = with_paths(&plot.paths, need.origin, building, &own);
            for (door, answer) in &done {
                assert!(answer.is_ok(), "{id} {form:?}: {door} {answer:?}");
            }
            for r in &rects[own.len()..] {
                assert!(r[0] >= 0 && r[1] >= 0 && r[2] <= need.width && r[3] <= need.depth);
                assert!(
                    own.iter().all(|s| !overlaps(*r, *s)),
                    "{id} {form:?}: {r:?}"
                );
                let porch = plot.paths.doors().iter().any(|d| {
                    holds(
                        *r,
                        [need.origin[0] + d.point[0], need.origin[1] + d.point[1]],
                    )
                });
                assert!(
                    !overlaps(*r, building) || porch,
                    "{id} {form:?}: {r:?} in the box"
                );
            }
            let (before, after) = (components(&own), components(&rects));
            assert_eq!(after, before, "{id} {form:?}: a path stands apart");
            // the site as the game reads it carries them
            let site = plot.site_of(form).unwrap();
            let laid = site.surfaces.iter().filter(|s| s.name == "path").count();
            assert_eq!(laid, rects.len() - own.len(), "{id} {form:?}");
            // `PARCEL-87`: the grocery's loading door stands in a recess the path to its loading
            // staff's door crosses: the bay's paving before and behind the path, apart from every
            // other surface; the home goods store's stands in one no path crosses
            let mut recess = Vec::new();
            layout.recess(&rects[own.len()..], &mut recess);
            let pieces = match id.as_str() {
                "building.commercial.grocery_store_1" => 2,
                "building.commercial.home_goods_store_1" => 1,
                _ => 0,
            };
            assert_eq!(recess.len(), pieces, "{id} {form:?}");
            let laid = site.surfaces.iter().filter(|s| s.name == "recess").count();
            assert_eq!(laid, recess.len(), "{id} {form:?}");
            for piece in &recess {
                assert!(rects.iter().all(|r| !overlaps(*r, piece.rect)), "{id} {form:?}: {piece:?}");
            }
            assert_eq!(before, 1, "{id} {form:?}: the paving in pieces");
        }
    }
}

/// The user's remark of 2026-12-09 as a rule for every kind: the doors pack's row house states
/// its six back doors (the model's `service` doors), each inside its garden's fence: none gets a
/// path, each stopped by a wall ring of the model (named in the record), no paving of the site
/// crosses an edge of any ring in any form, and the row is served as before.
#[test]
fn a_row_houses_back_doors_in_their_fenced_gardens_get_no_path() {
    // the doors pack's row house (drafted from the facts: its six back doors stated) with the
    // garden fences of the installed model, which the facts' one ring lacks: the frozen pack's
    // footprint of the same model, part-local
    let (_, mut manifest, _) = (doors_entries().unwrap().into_iter())
        .find(|(_, m, _)| m.asset_id == "building.residential.rowhouse_1")
        .expect("the doors pack's row house");
    let frozen = (crate::nodes::sim::core::street_scene::frozen_entries()
        .unwrap()
        .into_iter())
    .find(|(_, m, _)| m.asset_id == "building.residential.rowhouse_1")
    .expect("the frozen row house")
    .1;
    assert_eq!(manifest.mesh_parts[0].footprint.len(), 1);
    manifest.mesh_parts[0].footprint = frozen.mesh_parts[0].footprint.clone();
    assert_eq!(manifest.mesh_parts[0].footprint.len(), 9);
    let mut registry = AssetRegistry::new();
    let id = manifest.qualified_id("kuopio-doors");
    registry.register("kuopio-doors", manifest, String::new());
    let entry = registry.get(&id).unwrap().clone();
    let row = RowInputs::read(&entry).expect("served");
    assert_eq!(row.paths().doors().len(), 6);
    let rings = row.paths().rings();
    let mut record = Vec::new();
    for form in (0..PlotForm::COUNT).map(PlotForm::of_index) {
        let Some(layout) = RowLayout::of_form(&row, form) else {
            continue;
        };
        let mut own: Vec<ShopSurface> = Vec::new();
        layout.surfaces(&row, &mut own);
        let own: Vec<[i64; 4]> = own.iter().map(|s| s.rect).collect();
        let origin = layout.need().origin;
        let (rects, done) = with_paths(row.paths(), origin, layout.building(), &own);
        assert_eq!(rects.len(), own.len(), "{form:?}: a path laid");
        for (door, answer) in &done {
            let Err(Blocked { ring }) = answer else {
                panic!("{form:?}: {door} {answer:?}");
            };
            if form.index() == 0 {
                record.push((door.clone(), *ring, rings[*ring].len()));
            }
        }
        for r in &own {
            for ring in rings {
                for i in 0..ring.len() {
                    let [p, q] = [ring[i], ring[(i + 1) % ring.len()]]
                        .map(|v| [v[0] + origin[0], v[1] + origin[1]]);
                    assert!(!crosses_open(p, q, *r), "{form:?}: {r:?} crosses a wall");
                }
            }
        }
        assert_eq!(layout.to_site(&row).site.surfaces.len(), own.len());
    }
    eprintln!("P13M row house back doors (door, ring, ring points): {record:?}");
}
