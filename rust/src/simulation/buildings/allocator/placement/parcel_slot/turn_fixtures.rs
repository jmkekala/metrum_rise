// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `turn_tests` that other test modules use too.

use crate::assets::AssetManifest;
use crate::nodes::sim::core::SimCore;
use crate::simulation::buildings::allocator::LandId;
use crate::simulation::buildings::allocator::placement::parcel_slot::growth_fixtures::{
    execute, scan,
};
use crate::simulation::economy::demand::DemandSpawnAction;
use crate::simulation::parcels::book::fixtures::{check, zone};
use crate::simulation::parcels::book::open_fixtures::open_town;
use crate::simulation::parcels::frontage::LineValue;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::types::Point;
use std::collections::BTreeMap;

pub(super) const LAND: LandUse = LandUse::ResidentialHigh;

// An apartment house of `cells` x 3 cells of 10 m, authored, a family of its own.
pub(super) fn apartment(cells: u32) -> AssetManifest {
    let manifest = format!(
        r#"
asset_id = "building.residential.slab_{cells}"
display_name = "Slab"
asset_set = "slab_{cells}"

[building]
placement_mode = "zoned_private"
zone_type = "residential"
density = "high"
lot_width_cells = {cells}
lot_depth_cells = 3
frontage_forward = [0, 0, -1]
level = 1
household_capacity = 12
flat_size_m2 = 60.0

[[mesh_parts]]
name = "walls"
position = [0, 0, 0]
rotation_degrees = [0, 0, 0]
scale = 1

[[mesh_parts.lods]]
file = "building-type-b.glb"
distance_min_m = 0

[[anchors]]
type = "entrance"
name = "main"
position = [0, 0, -15]
forward = [0, 0, -1]
"#
    );
    let mut manifest: AssetManifest = toml::from_str(&manifest).unwrap();
    manifest.validate().unwrap();
    let half = cells as f32 * 5.0 - 4.0;
    manifest.mesh_parts[0].imported_bounds = Some([[-half, 0.0, -9.0], [half, 12.0, 5.0]]);
    manifest
}

// The three families into the registry of `core`.
pub(super) fn slabs(core: &mut SimCore) {
    for cells in [3, 5, 7] {
        core.allocator
            .registry
            .register("fixture", apartment(cells), String::new());
    }
}

// The open town with the three families, two stretches of its main street zoned for them beside
// houses.
pub(super) fn town() -> SimCore {
    let mut core = open_town();
    slabs(&mut core);
    for (land_use, z, from, to) in [
        (LAND, 108.0, -400.0, -20.0),
        (LandUse::ResidentialLow, 92.0, -400.0, -250.0),
        (LAND, 92.0, -250.0, 60.0),
    ] {
        assert!(zone(&mut core, LineValue::Land(land_use), (from, z), (to, z)));
    }
    core.adopt_book_and_seal_take();
    check(&mut core, "zoned");
    core
}

pub(super) fn cells_of(asset: &str) -> u32 {
    asset.rsplit('_').next().unwrap().parse().unwrap()
}

// The scan's candidates on residential high land, by land.
pub(super) fn offered(core: &mut SimCore) -> BTreeMap<u64, String> {
    let found = scan(core);
    (found.residential.iter())
        .filter(|c| c.action.asset_id.starts_with("fixture:"))
        .map(|c| (LandId::raw(c.action.parcel_id), c.action.asset_id.clone()))
        .collect()
}

// Every zoned block's free polygons, in world millimetres, by key.
pub(super) fn free(core: &SimCore) -> BTreeMap<u64, Vec<Point>> {
    (core.parcels.painted_blocks())
        .flat_map(|(block, e)| {
            (e.free_parcels().iter().zip(&e.keys))
                .map(move |(p, &key)| (key, core.parcels.to_world(block, &p.polygon).unwrap()))
        })
        .collect()
}

// Hour after hour of growth until none is placed, the book from nothing after each building: the
// buildings placed, by family.
pub(super) fn grow(core: &mut SimCore) -> BTreeMap<u32, u32> {
    let mut placed: BTreeMap<u32, u32> = BTreeMap::new();
    for _ in 0..12 {
        let mut any = false;
        for (raw, asset_id) in offered(core) {
            let action = DemandSpawnAction {
                parcel_id: LandId::from_raw(raw),
                asset_id: asset_id.clone(),
            };
            if execute(core, &action).is_ok() {
                check(core, &asset_id);
                *placed.entry(cells_of(&asset_id)).or_default() += 1;
                any = true;
            }
        }
        if !any {
            break;
        }
    }
    assert!(offered(core).is_empty(), "the land is full");
    placed
}
