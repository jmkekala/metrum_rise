// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `rows::tests` that other test modules use too.

use crate::assets::{AssetEntry, AssetManifest, AssetRegistry};
use crate::assets::test_pack::{DOORS_PACK, TEST_PACK, doors_entries, frozen_entries};
use crate::simulation::parcels::plot::rows::inputs::RowInputs;
use crate::simulation::parcels::plot::rows::layout::RowLayout;
use crate::simulation::parcels::plot::shops::ShopSurface;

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

pub(super) fn pack_row(name: &str) -> RowInputs {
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
pub(super) fn entry(pack: &str, manifest: AssetManifest) -> AssetEntry {
    let id = manifest.qualified_id(pack);
    let mut registry = AssetRegistry::new();
    registry.register(pack, manifest, String::new());
    registry.get(&id).expect("registered").clone()
}

const ROW_HOUSE: &str = "building.residential.rowhouse_1";

// The doors pack's row house: six entrances, one a dwelling (the new form).
pub(super) fn doors_manifest() -> AssetManifest {
    let entries = doors_entries().expect("the doors pack");
    (entries.into_iter())
        .find(|(_, m, _)| m.asset_id == ROW_HOUSE)
        .expect("its row house")
        .1
}

// The frozen pack's row house: one entrance for six dwellings (the old form), its garden fences
// among its footprint's rings.
pub(super) fn frozen_manifest() -> AssetManifest {
    let entries = frozen_entries().expect("the frozen pack");
    (entries.into_iter())
        .find(|(_, m, _)| m.asset_id == ROW_HOUSE)
        .expect("its row house")
        .1
}

pub(super) fn doors_entry() -> AssetEntry {
    entry(DOORS_PACK, doors_manifest())
}

pub(super) fn doors_row() -> RowInputs {
    RowInputs::read(&doors_entry()).expect("the doors pack's row house is served")
}

fn corners(r: [i64; 4]) -> [[i64; 2]; 4] {
    [[r[0], r[1]], [r[2], r[1]], [r[2], r[3]], [r[0], r[3]]]
}

pub(super) fn paving(layout: &RowLayout, row: &RowInputs) -> Vec<ShopSurface> {
    let mut rects = Vec::new();
    layout.surfaces(row, &mut rects);
    rects
}

// Every way of the layout in R's frame: each door's to the street, then each place's stop way.
pub(super) fn ways(layout: &RowLayout, row: &RowInputs) -> Vec<Vec<[i64; 2]>> {
    let mut out: Vec<Vec<[i64; 2]>> = (0..row.entrances())
        .map(|j| layout.door_way(j, row).to_vec())
        .collect();
    out.extend((0..layout.places()).map(|i| layout.stop_way(i, row).to_vec()));
    out
}

// Every point of a layout's site in R's frame: the surfaces' corners, the Driveways, each
// place's corners, every way's points.
pub(super) fn frame_points(layout: &RowLayout, row: &RowInputs) -> Vec<[i64; 2]> {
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

/// Round P13p's cases of the row-house recipe ([`super::super::paved`]): both row houses of the
/// pack (one entrance), the doors pack's (six entrances, its six back doors' paths, each stopped
/// by its garden's fence) and the frozen pack's, in every form a row takes (the court at either
/// end, every step of the run).
pub(in crate::simulation::parcels::plot) fn paved_forms(out: &mut Vec<crate::simulation::parcels::plot::paved_fixtures::Paved>) {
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
            out.push(crate::simulation::parcels::plot::paved_fixtures::Paved {
                name: format!("{name} form {}", form.index()),
                rects,
                paths: own,
                building: layout.building(),
                need,
            });
        }
    }
}
