// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `strand_dump` that other test modules use too.

use crate::assets::{AssetManifest, scan_pack_dir};
use crate::assets::authoring::glb_bounds::glb_bounds;
use crate::nodes::sim::core::state::SimCore;
use crate::simulation::core::config::WorldConfig;
use std::path::Path;

pub(super) fn load(source: &str, mods: &str) -> SimCore {
    let mut core = SimCore::new(WorldConfig::new(2048.0, 2048.0, 40.0, 10.0));
    use_packs(&mut core, mods);
    core.load_game_internal(source).unwrap();
    core
}

pub(super) fn use_packs(core: &mut SimCore, mods: &str) {
    core.replace_asset_registry(pack_entries(mods));
}

// The assets of the packs in the folder `mods` with their parts' bounds, as the registry takes them.
pub(super) fn pack_entries(mods: &str) -> impl Iterator<Item = (String, AssetManifest, String)> {
    let scan = scan_pack_dir(Path::new(mods));
    assert!(!scan.packs.is_empty(), "{:?}", scan.warnings);
    scan.packs.into_iter().flat_map(|pack| {
        let pack_id = pack.pack.pack_id;
        pack.assets
            .into_iter()
            .map(move |(mut manifest, dir)| {
                for part in &mut manifest.mesh_parts {
                    let model = part.lods.first().map(|lod| Path::new(&dir).join(&lod.file));
                    part.imported_bounds = model.and_then(|model| glb_bounds(&model).ok());
                }
                (pack_id.clone(), manifest, dir)
            })
    })
}
