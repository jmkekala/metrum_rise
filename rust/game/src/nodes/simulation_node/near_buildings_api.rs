// SPDX-License-Identifier: GPL-3.0-or-later

//! Where the buildings of chosen assets stand round the camera, for what is drawn inside them from
//! near: the people in the gym (`docs/buildings.md` "Life inside").

use super::*;
use crate::nodes::sim::render::building_lod::pack_transform;
use crate::nodes::sim::render::buildings::building_part_pose;

#[godot_api(secondary)]
impl SimulationNode {
    /// The finished buildings of the assets `asset_ids` whose middle lies within `radius_m` of `near`:
    /// `key` (the same for as long as it stands), `asset` (its place in `asset_ids`) and `pose`, the
    /// drawn pose of its first mesh as a row-major 3×4. `false` while the simulation thread holds
    /// the core. `O(buildings of the chunks in reach)`.
    #[func]
    pub fn get_buildings_near(
        &self,
        near: Vector3,
        radius_m: f32,
        asset_ids: PackedStringArray,
    ) -> Variant {
        let Some(mut core) = self.try_lock_core() else {
            return false.to_variant();
        };
        core.prepare_site_queries();
        let wanted: Vec<String> = asset_ids.as_slice().iter().map(GString::to_string).collect();
        let (middle, reach) = (Vector2::new(near.x, near.z), Vector2::splat(radius_m));
        let mut found = VarArray::new();
        for i in core.buildings_in(middle - reach, middle + reach) {
            let building = &core.allocator.buildings[i];
            let at = Vector2::new(building.center_x, building.center_y);
            let Some(asset) = wanted.iter().position(|id| *id == building.asset_id) else {
                continue;
            };
            if building.is_under_construction() || middle.distance_to(at) > radius_m {
                continue;
            }
            let entry = core.allocator.registry.get(&building.asset_id);
            let Some(part) = entry.and_then(|entry| entry.manifest.mesh_parts.first()) else {
                continue;
            };
            let (y, facing) = (building.support_height_m, building.facing_dir);
            let pose = pack_transform(building_part_pose(at, y, facing, entry, part));
            found.push(
                &vdict! {
                    "key": core.building_key(i),
                    "asset": asset as i64,
                    "pose": PackedFloat32Array::from(pose.as_slice()),
                }
                .to_variant(),
            );
        }
        found.to_variant()
    }
}
