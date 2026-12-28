// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `pile_bed::tests` that other test modules use too.

use crate::assets::asset::AssetManifest;
use crate::assets::asset::pile_bed::PileBed;

/// The manifest of the test stack of `fill` (`full`, `low`), as big as the models project's.
pub(crate) fn stack_toml(fill: &str) -> String {
    let height = if fill == "full" { 2.95 } else { 1.13 };
    format!(
        "asset_id = \"prop.logs.{fill}\"\ndisplay_name = \"Stack\"\n
[prop]\ncategory = \"forestry\"\nbounding_size_m = [6.3, {height}, 5.1]\nsnap_mode = \"free\"\nterrain_behavior = \"conform_to_surface\"
[prop.log_stack]\nfill = \"{fill}\"\ncell_m = [6.5, 5.5]\nvariants = [\"spruce_pine\"]\n
[[lods]]\nfile = \"stack_lod0.glb\"\ndistance_min_m = 0\n"
    )
}

/// A pile bed of the test stacks.
pub(crate) fn pile(min: [f32; 2], max: [f32; 2]) -> PileBed {
    PileBed { min, max, stack: "prop.logs.full".into(), low: "prop.logs.low".into() }
}

/// Registers `manifest` in `pack` with the two test stacks and a pile bed of `cells` cells
/// along its front, a metre behind it, its lot widened to hold them.
pub(crate) fn register_landing(
    registry: &mut crate::assets::AssetRegistry,
    pack: &str,
    mut manifest: AssetManifest,
    cells: usize,
) {
    for fill in ["full", "low"] {
        registry.register(pack, stack_toml(fill).parse().unwrap(), String::new());
    }
    let ([x, front], to_front) = manifest.front_edge().expect("a cardinal frontage");
    assert_eq!((x, front), (0.0, 1.0), "the fixtures front +Z");
    let half = cells as f32 * 6.5 / 2.0;
    let building = manifest.building.as_mut().unwrap();
    building.lot_width_cells = building.lot_width_cells.max((half / 5.0).ceil() as u16);
    building.pile_bed = Some(pile([-half, to_front - 6.5], [half, to_front - 1.0]));
    let building = manifest.building.as_ref().unwrap();
    building.validate_pile_bed(&manifest).expect("the bed");
    registry.register(pack, manifest, String::new());
}
