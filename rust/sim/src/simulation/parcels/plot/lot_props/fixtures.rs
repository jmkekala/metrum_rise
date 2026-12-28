// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `lot_props::tests` that other test modules use too.

use crate::assets::AssetRegistry;

#[cfg(test)]
/// The lot props' test pack registered alone: prop indices from 0.
pub(super) fn registry() -> AssetRegistry {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../godot/tests/mods/lot-props/assets");
    let mut registry = AssetRegistry::default();
    for folder in std::fs::read_dir(dir).unwrap() {
        let text = std::fs::read_to_string(folder.unwrap().path().join("asset.toml")).unwrap();
        registry.register("lot-props", text.parse().unwrap(), String::new());
    }
    registry
}

/// The yard lamps of factories and row houses as a pack states them (`PARCEL-94`), beside the test
/// pack's lamps of the shops: a single car park lamp and the 12 m mast by its docks in the `industry`
/// set, the low lamp in the `row` set.
pub fn with_yard_lamps(registry: &mut AssetRegistry) {
    let prop = |name: &str, bounds: [f32; 3], half: f32, lamp: &str, uses: &[(&str, &str, u8, u8)]| {
        let rows: String = (uses.iter())
            .map(|(set, slot, count, rank)| {
                format!("[[prop.yard.use]]\nset = \"{set}\"\nslot = \"{slot}\"\ncount = {count}\nrank = {rank}\n")
            })
            .collect();
        format!(
            "asset_id = \"prop.yard.{name}\"\ndisplay_name = \"{name}\"\ntags = [\"yard\"]\n\
             [[lods]]\nfile = \"{name}_0.glb\"\ndistance_min_m = 0.0\n\
             [[lods]]\nfile = \"{name}_1.glb\"\ndistance_min_m = 30.0\n\
             [[lods]]\nfile = \"{name}_2.glb\"\ndistance_min_m = 100.0\n[prop]\ncategory = \"yard\"\n\
             bounding_size_m = {bounds:?}\nsnap_mode = \"free\"\n\
             terrain_behavior = \"conform_to_surface\"\n[prop.yard]\n\
             footprint = [[-{half}, -{half}], [{half}, -{half}], [{half}, {half}], [-{half}, {half}]]\n\
             front = true\nvariants = [\"grey\"]\nlamp = {lamp}\n{rows}"
        )
    };
    let arm = "{ height_m = 6.0, offset_m = 0.75 }";
    for text in [
        prop("pysakointivalaisin_yksivartinen", [0.35, 6.11, 1.15], 0.175, arm, &[("industry", "island", 1, 0)]),
        prop("pihavalaisin_hattu", [0.58, 3.5, 0.58], 0.054, "{ height_m = 3.3 }", &[("row", "island", 1, 0)]),
        prop("pihavalomasto_kolme_valoa", [2.82, 12.15, 1.04], 0.3, "{ height_m = 12.0 }", &[("industry", "dock_side", 2, 0)]),
    ] {
        registry.register("lamps", text.parse().unwrap(), String::new());
    }
}
