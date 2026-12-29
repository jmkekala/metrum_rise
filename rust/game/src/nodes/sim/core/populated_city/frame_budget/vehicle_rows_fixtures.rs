// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `vehicle_rows` that other test modules use too.

use crate::assets::{AssetRegistry, scan_pack_dir};
use crate::nodes::sim::core::state::SimCore;
use crate::nodes::sim::render::vehicle_catalogue::VehicleCatalogue;

// Installs the bundled vehicles pack's catalogue on `core`, as the game's pack load does.
pub(super) fn install_bundled_catalogue(core: &mut SimCore) {
    let mods = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../godot/bootstrap/mods");
    let mut registry = AssetRegistry::new();
    for pack in scan_pack_dir(&mods).packs {
        for (manifest, directory) in pack.assets {
            registry.register(&pack.pack.pack_id, manifest, directory);
        }
    }
    core.vehicle_catalogue = VehicleCatalogue::from_registry(&registry);
    core.vehicle_catalogue.revision = 1;
    core.vehicle_ground_support = core.vehicle_catalogue.ground_supports();
    core.vehicle_ground_generation += 1;
}
