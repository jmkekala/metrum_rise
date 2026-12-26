// SPDX-License-Identifier: GPL-3.0-or-later

//! Building-specific rendering logic for Godot interaction.
//!
//! Handles building instance transform generation and construction-site visuals.

use crate::assets::{AssetEntry, MeshPart};
use crate::nodes::sim::core::SimCore;
use crate::simulation::buildings::allocator::building_local_xz_basis;
use crate::simulation::core::scheduler::{SLOTS_PER_DAY, SLOTS_PER_MINUTE};
use godot::prelude::*;

impl SimCore {
    // ── Building Renderer ──

    pub(crate) fn get_service_building_preview_part_transforms_internal(
        &self,
        asset_id: &str,
        center_2d: Vector2,
        support_height_m: f32,
        facing_dir: Vector2,
    ) -> PackedFloat32Array {
        let Some(entry) = self.allocator.registry.get(asset_id) else {
            return PackedFloat32Array::new();
        };

        let mut buffer = Vec::with_capacity(entry.manifest.mesh_parts.len() * 12);
        for part in &entry.manifest.mesh_parts {
            push_building_part_transform_for_pose(
                &mut buffer,
                center_2d,
                support_height_m,
                facing_dir,
                Some(entry),
                part,
            );
        }

        PackedFloat32Array::from_iter(buffer)
    }

    /// Continuous absolute slot clock, for presentation interpolation between slots.
    pub(crate) fn construction_clock_slots(&self) -> f64 {
        let seconds_per_minute = self.time.seconds_per_minute().max(f64::EPSILON);
        let minute_fraction = (self.time.time_elapsed / seconds_per_minute).clamp(0.0, 1.0);
        let minute_start = u64::from(self.time.day_index.saturating_sub(1)) * SLOTS_PER_DAY
            + u64::from(self.time.minute_of_day) * SLOTS_PER_MINUTE;
        minute_start as f64 + minute_fraction * SLOTS_PER_MINUTE as f64
    }
}

fn push_building_part_transform_for_pose(
    buffer: &mut Vec<f32>,
    center_2d: Vector2,
    world_y: f32,
    facing_dir: Vector2,
    entry: Option<&AssetEntry>,
    part: &MeshPart,
) {
    buffer.extend_from_slice(&super::building_lod::pack_transform(building_part_pose(
        center_2d, world_y, facing_dir, entry, part,
    )));
}

/// Shared placed mesh transform for gameplay batches and service-placement previews.
pub(crate) fn building_part_pose(
    center_2d: Vector2,
    world_y: f32,
    facing_dir: Vector2,
    entry: Option<&AssetEntry>,
    part: &MeshPart,
) -> glam::Mat4 {
    let (basis_x, basis_z) = building_local_xz_basis(facing_dir, building_frontage_forward(entry));
    let local = part.local_transform();
    let part_x_axis = basis_x * local.matrix3.x_axis.x + basis_z * local.matrix3.x_axis.z;
    let part_z_axis = basis_x * local.matrix3.z_axis.x + basis_z * local.matrix3.z_axis.z;
    let translation = center_2d + basis_x * local.translation.x + basis_z * local.translation.z;

    glam::Mat4::from_cols(
        glam::Vec4::new(part_x_axis.x, 0.0, part_x_axis.y, 0.0),
        glam::Vec4::new(0.0, local.matrix3.y_axis.y, 0.0, 0.0),
        glam::Vec4::new(part_z_axis.x, 0.0, part_z_axis.y, 0.0),
        glam::Vec4::new(
            translation.x,
            world_y + local.translation.y,
            translation.y,
            1.0,
        ),
    )
}

fn building_frontage_forward(entry: Option<&AssetEntry>) -> [f32; 3] {
    entry
        .map(|entry| entry.manifest.building_frontage_forward())
        .unwrap_or([0.0, 0.0, 1.0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn building_part_pose_matches_editor_yaw_scale_and_pivot() {
        for yaw in [-90.0_f32, -31.0, 0.0, 47.0, 90.0] {
            for heading in [-2.4_f32, 0.0, 1.2, std::f32::consts::PI] {
                let mut part = MeshPart::single_lod0("rotated", "unused.glb");
                part.position = [2.0, 3.0, -1.0];
                part.rotation_degrees = [0.0, yaw, 0.0];
                part.scale = 2.0;
                part.pivot_offset = Some([0.5, 0.25, -0.75]);
                let mut buffer = Vec::new();
                let origin = Vector3::new(11.0, 17.0, -5.0);
                push_building_part_transform_for_pose(
                    &mut buffer,
                    Vector2::new(origin.x, origin.z),
                    origin.y,
                    Vector2::new(heading.sin(), heading.cos()),
                    None,
                    &part,
                );
                let actual = Transform3D::new(
                    Basis::from_cols(
                        Vector3::new(buffer[0], buffer[4], buffer[8]),
                        Vector3::new(buffer[1], buffer[5], buffer[9]),
                        Vector3::new(buffer[2], buffer[6], buffer[10]),
                    ),
                    Vector3::new(buffer[3], buffer[7], buffer[11]),
                );
                // Independent oracle: the editor uses Godot's positive-Y Basis, not our helper.
                let building = Basis::from_axis_angle(Vector3::UP, heading);
                let rotation = Basis::from_axis_angle(Vector3::UP, yaw.to_radians());
                for point in [Vector3::ZERO, Vector3::RIGHT, Vector3::UP, Vector3::BACK] {
                    let expected = origin
                        + building
                            * (Vector3::new(2.0, 3.0, -1.0)
                                + rotation * ((point + Vector3::new(0.5, 0.25, -0.75)) * 2.0));
                    assert!((actual * point).distance_to(expected) < 1e-5);
                }
            }
        }
    }

    fn assert_vec2_close(actual: Vector2, expected: Vector2) {
        assert!(
            (actual.x - expected.x).abs() < 1e-5 && (actual.y - expected.y).abs() < 1e-5,
            "expected ({:.3}, {:.3}), got ({:.3}, {:.3})",
            expected.x,
            expected.y,
            actual.x,
            actual.y
        );
    }

    #[test]
    fn test_building_basis_aligns_authored_front_to_road_facing_dir() {
        let world_front = Vector2::new(0.0, -1.0);

        let (basis_x, basis_z) = building_local_xz_basis(world_front, [0.0, 0.0, 1.0]);
        assert_vec2_close(basis_x * 0.0 + basis_z * 1.0, world_front);

        let (basis_x, basis_z) = building_local_xz_basis(world_front, [0.0, 0.0, -1.0]);
        assert_vec2_close(basis_x * 0.0 + basis_z * -1.0, world_front);
    }
}
