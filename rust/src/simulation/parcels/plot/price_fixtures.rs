// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `price` that other test modules use too.

use crate::assets::AssetRegistry;
use crate::assets::asset::PlotNeed;
use crate::assets::authoring::glb_bounds::glb_bounds;
use crate::assets::scanner::scan_pack;
use crate::simulation::parcels::plot::HouseInputs;
use rayon::prelude::*;
use std::path::Path;

/// A house of the pack as the record reads it.
pub(super) struct PackHouse {
    pub(super) id: String,
    pub(super) inputs: HouseInputs,
    pub(super) authored: PlotNeed,
}

/// The residential-low houses of the pack at `PLOT_PACK`, sorted by id, with each part's imported
/// bounds read from its first level of detail, as the game's bridge sets them before the
/// registry derives the walls.
pub(super) fn pack_houses() -> Vec<PackHouse> {
    let pack = std::env::var_os("PLOT_PACK").expect("PLOT_PACK names the Kuopio pack's folder");
    let mut warnings = Vec::new();
    let scanned = scan_pack(Path::new(&pack), &mut warnings).expect("a pack");
    assert!(warnings.is_empty(), "{warnings:?}");
    let mut registry = AssetRegistry::new();
    for (mut manifest, dir) in scanned.assets {
        for part in &mut manifest.mesh_parts {
            let lod = Path::new(&dir).join(&part.lods[0].file);
            part.imported_bounds = Some(glb_bounds(&lod).expect("the model's bounds"));
        }
        registry.register(&scanned.pack.pack_id, manifest, dir);
    }
    let mut houses: Vec<PackHouse> = registry
        .buildings_for_zone_density(crate::assets::ZoneClass::Residential, "low")
        .iter()
        .map(|id| {
            let entry = registry.get(id).expect("a registered asset");
            PackHouse {
                id: id.clone(),
                inputs: HouseInputs::read(entry).unwrap_or_else(|r| panic!("{id}: {r:?}")),
                authored: entry.plot_need().expect("a need"),
            }
        })
        .collect();
    houses.sort_by(|a, b| a.id.cmp(&b.id));
    houses
}
