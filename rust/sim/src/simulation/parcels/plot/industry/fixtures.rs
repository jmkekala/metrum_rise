// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `industry::tests` that other test modules use too.

use crate::assets::AssetManifest;
#[cfg(test)]
use crate::assets::AssetRegistry;
use crate::simulation::parcels::plot::industry::inputs::IndustryInputs;
use crate::simulation::parcels::plot::industry::layout::IndustryLayout;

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

pub(super) fn pack_factory(i: usize) -> IndustryInputs {
    let (_, lo, hi, door, places, doors) = PACK[i];
    IndustryInputs::of(lo, hi, door, places, doors)
}

/// The recipe rectangle `W x D` of each factory of [`PACK`], by name: what the landing cut's
/// record reads (`docs/parcels.md` section 20.28).
pub fn pack_needs() -> Vec<(&'static str, i64, i64)> {
    (0..PACK.len())
        .map(|i| {
            let need = IndustryLayout::make(&pack_factory(i)).need();
            (PACK[i].0, need.width, need.depth)
        })
        .collect()
}

#[cfg(test)]
/// The pack's factories as read from the pack equal [`PACK`].
pub(super) fn assert_pack_table(factories: &[crate::simulation::parcels::plot::industry::price_fixtures::PackFactory]) {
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

#[cfg(test)]
pub(super) fn corners(r: [i64; 4]) -> [[i64; 2]; 4] {
    [[r[0], r[1]], [r[2], r[1]], [r[2], r[3]], [r[0], r[3]]]
}

#[cfg(test)]
/// Every point of a layout's site in asset-local millimetres: the surfaces' corners, the
/// Driveways and gates, each place's and each bay's corners, the door way and the stop ways.
pub(super) fn layout_points(layout: &IndustryLayout) -> Vec<[i64; 2]> {
    frame_points(layout)
        .iter()
        .map(|&p| layout.local_mm(p))
        .collect()
}

#[cfg(test)]
// The same points in R's frame.
pub(super) fn frame_points(layout: &IndustryLayout) -> Vec<[i64; 2]> {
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

#[cfg(test)]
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

#[cfg(test)]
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
pub(super) fn factory_manifest(loading: &str) -> AssetManifest {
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
pub const RECESSED: [[f32; 2]; 8] = [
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
pub fn recessed_manifest(rings: Vec<Vec<[f32; 2]>>) -> AssetManifest {
    let mut manifest = factory_manifest(
        "\n[[anchors]]\ntype = \"loading_door\"\nname = \"dock\"\nposition = [-9, 0, 4]\n\
         forward = [0, 0, 1]\nwidth_m = 2.6\n",
    );
    manifest.mesh_parts[0].footprint = rings;
    manifest
}
