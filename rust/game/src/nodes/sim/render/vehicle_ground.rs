// SPDX-License-Identifier: GPL-3.0-or-later

//! Rigid vehicle support over road, apron and pad boundaries.

use crate::nodes::sim::core::SimCore;
use godot::prelude::{Vector2, Vector3};
use rayon::prelude::*;

// Covers the f32 rounding of contact offsets around a pose's position, with a wide margin; a
// contact outside the gather is still answered exactly, by its own query.
const CONTACT_SLACK_M: f64 = 0.01;
// The most wheel contacts a model may have: nine a wheel, eight wheels (a forest machine).
const MAX_WHEEL_CONTACTS: usize = 72;

/// Default horizontal camera distance for the exact off-lane vehicle support solve.
pub(crate) const VEHICLE_GROUND_FULL_DETAIL_M: f32 = 250.0;

const VEHICLE_SURFACE_CLEARANCE_M: f32 = 0.02;

impl SimCore {
    /// Shared render-only off-lane solve for snapshots and interpolated poses at one camera.
    pub(crate) fn vehicle_ground_pose(
        &self,
        vehicle: u8,
        position: Vector2,
        heading: Vector3,
        camera_position: Option<Vector2>,
    ) -> (f32, [Vector3; 3]) {
        if camera_position.is_none_or(|camera| {
            camera.distance_squared_to(position)
                <= self.vehicle_ground_full_detail_m * self.vehicle_ground_full_detail_m
        }) {
            return self.vehicle_ground_pose_exact(vehicle, position, heading);
        }
        let support = self
            .vehicle_ground_support
            .get(vehicle as usize)
            .unwrap_or(&self.vehicle_ground_support[0]);
        self.with_graded_surface(|surface, scratch| {
            let (x, z) = (f64::from(position.x), f64::from(position.y));
            let reach = f64::from(support.reach_m) + CONTACT_SLACK_M;
            surface.roadbed.prepare_local_surface_query(
                [x - reach, z - reach, x + reach, z + reach],
                &mut scratch.road_surface,
            );
            let mut gathered = false;
            let (height, normal) = scratch
                .road_surface
                .height_and_normal_at(position.x, position.y)
                .map(|(height, normal)| (f64::from(height), normal.to_array().map(f64::from)))
                .unwrap_or_else(|| {
                    surface.gather_near(x, z, reach, scratch);
                    gathered = true;
                    surface.surface_height_and_normal_near(x, z, scratch)
                });
            let heading = horizontal_heading(heading);
            let basis = ground_vehicle_basis(
                heading,
                Vector3::from_array(normal.map(|value| value as f32)),
            );
            let mut support_y = height as f32;
            for point in &support.contacts {
                let offset = basis[0] * point.x + basis[1] * point.y + basis[2] * point.z;
                let contact = position + Vector2::new(offset.x, offset.z);
                let contact_height = if let Some(height) =
                    scratch.road_surface.height_at(contact.x, contact.y)
                {
                    height
                } else {
                    if !gathered {
                        // All-road poses need no graded preparation. The first rotated contact
                        // outside road coverage gathers once for the remaining ground reads.
                        surface.gather_near(x, z, reach, scratch);
                        gathered = true;
                    }
                    surface.ground_height_near(f64::from(contact.x), f64::from(contact.y), scratch)
                        as f32
                };
                support_y = support_y.max(contact_height - offset.y);
            }
            (support_y + VEHICLE_SURFACE_CLEARANCE_M, basis)
        })
    }

    /// Replaces a model's support profile, false for a model that does not exist. Its contacts
    /// decide its pose on every bay, so the parked poses go with it. O(bays). The game sets every
    /// profile from the catalogue's wheel facts (`rebuild_vehicle_catalogue`).
    #[cfg(test)]
    pub(crate) fn set_vehicle_ground_support(
        &mut self,
        vehicle: usize,
        profile: VehicleGroundSupport,
    ) -> bool {
        let Some(target) = self.vehicle_ground_support.get_mut(vehicle) else {
            return false;
        };
        *target = profile;
        self.parking.invalidate_all_ground();
        self.vehicle_ground_generation += 1;
        true
    }

    /// The farthest any loaded model's contact lies from its origin, metres. O(models).
    pub(crate) fn vehicle_contact_reach_m(&self) -> f32 {
        self.vehicle_ground_support
            .iter()
            .map(|support| support.reach_m)
            .fold(0.0, f32::max)
    }

    /// Exact rigid support reference used near the camera and by non-render inspection/tests.
    pub(crate) fn vehicle_ground_pose_exact(
        &self,
        vehicle: u8,
        position: Vector2,
        heading: Vector3,
    ) -> (f32, [Vector3; 3]) {
        let support = self
            .vehicle_ground_support
            .get(vehicle as usize)
            .unwrap_or(&self.vehicle_ground_support[0]);
        // Every contact lies within the support's reach of `position`: one gather of the graded
        // surface serves them all, with the per-point query's results (`TERRAIN-07-F`).
        self.with_graded_surface(|surface, scratch| {
            let (x, z) = (f64::from(position.x), f64::from(position.y));
            surface.gather_near(x, z, f64::from(support.reach_m) + CONTACT_SLACK_M, scratch);
            vehicle_support_pose(support, position, heading, |point| {
                let (x, z) = (f64::from(point.x), f64::from(point.y));
                surface.surface_height_near(x, z, scratch) as f32
            })
        })
    }

    /// [`Self::vehicle_ground_pose_exact`] for a parked car, on its own street or lot however
    /// many decks pass over it (`PARK-05`): `level` as `GradedSurface::parked_height_near` reads
    /// it. One gather and the same contacts, so O(contacts) as the exact solve.
    pub(crate) fn vehicle_parked_pose(
        &self,
        vehicle: u8,
        position: Vector2,
        heading: Vector3,
        level: Option<f32>,
    ) -> (f32, [Vector3; 3]) {
        let support = self
            .vehicle_ground_support
            .get(vehicle as usize)
            .unwrap_or(&self.vehicle_ground_support[0]);
        self.with_graded_surface(|surface, scratch| {
            let (x, z) = (f64::from(position.x), f64::from(position.y));
            surface.gather_near(x, z, f64::from(support.reach_m) + CONTACT_SLACK_M, scratch);
            vehicle_support_pose(support, position, heading, |point| {
                let (x, z) = (f64::from(point.x), f64::from(point.y));
                surface.parked_height_near(x, z, level, scratch) as f32
            })
        })
    }

    /// [`Self::vehicle_ground_pose_exact`] with a per-point surface query at every contact, the
    /// reference the gathered query must reproduce.
    #[cfg(test)]
    pub(crate) fn vehicle_ground_pose_per_point(
        &self,
        vehicle: u8,
        position: Vector2,
        heading: Vector3,
    ) -> (f32, [Vector3; 3]) {
        let support = self
            .vehicle_ground_support
            .get(vehicle as usize)
            .unwrap_or(&self.vehicle_ground_support[0]);
        vehicle_support_pose(support, position, heading, |point| {
            self.get_world_surface_height_internal(point)
        })
    }

    /// Corrects one render bucket in place. Input/index validation precedes every mutation.
    pub(crate) fn ground_vehicle_transforms(
        &self,
        vehicle: u8,
        transforms: &mut [f32],
        flags: &[u8],
        camera_position: Option<Vector2>,
    ) -> bool {
        if usize::from(vehicle) >= self.vehicle_ground_support.len()
            || transforms.len() != flags.len() * 12
            || !self.allocator.building_site_query_index_ready()
            || transforms.iter().any(|v| !v.is_finite())
        {
            return false;
        }
        self.solve_vehicle_transforms(vehicle, transforms, flags, camera_position);
        true
    }

    /// Allocation-free parallel fill of validated, stable-order snapshot/render buckets.
    pub(crate) fn solve_vehicle_transforms(
        &self,
        vehicle: u8,
        transforms: &mut [f32],
        flags: &[u8],
        camera_position: Option<Vector2>,
    ) {
        // The agents' frame job grounds cars on a background worker (inline there), the
        // simulation thread's snapshot in the shared pool (CODE-17, `RENDER-47`). No minimum
        // split: a flagged car's solve costs microseconds (`docs/vehicles.md`, the snapshot cost
        // split) and a snapshot bucket flags a few dozen of its cars, scattered in agent order,
        // so stolen halves keep splitting down to them.
        crate::thread_pools::install(|| {
            transforms
                .par_chunks_exact_mut(12)
                .zip(flags.par_iter())
                .for_each(|(transform, &flag)| {
                    if flag == 0 {
                        return;
                    }
                    let point = Vector2::new(transform[3], transform[11]);
                    let heading = Vector3::new(transform[2], 0.0, transform[10]);
                    let (height, [x, y, z]) =
                        self.vehicle_ground_pose(vehicle, point, heading, camera_position);
                    transform[0] = x.x;
                    transform[1] = y.x;
                    transform[2] = z.x;
                    transform[4] = x.y;
                    transform[5] = y.y;
                    transform[6] = z.y;
                    transform[8] = x.z;
                    transform[9] = y.z;
                    transform[10] = z.z;
                    transform[7] = height;
                });
        });
    }
}

/// Model-local support samples, prepared once per model when packs load (`RENDER-65`).
#[derive(Clone)]
pub(crate) struct VehicleGroundSupport {
    bounds: [f32; 4],
    contacts: Vec<Vector3>,
    // Largest contact distance from the model origin: every height sample of a pose lies
    // within it of the pose's position, since the pose basis is orthonormal.
    reach_m: f32,
}

impl Default for VehicleGroundSupport {
    fn default() -> Self {
        // Matches the renderer's procedural fallback body. Loaded meshes replace this before use.
        Self::from_valid_bounds([-0.9, -2.1, 0.9, 2.1], &[])
    }
}

impl VehicleGroundSupport {
    /// Contact set retained for independent geometric assertions in local regressions.
    #[cfg(test)]
    pub(crate) fn contacts(&self) -> &[Vector3] {
        &self.contacts
    }

    /// Validates geometry metadata and prepares a bounded contact set, outside the agent loop.
    pub(crate) fn new(bounds: [f32; 4], mesh_contacts: &[Vector3]) -> Option<Self> {
        if bounds.iter().any(|v| !v.is_finite())
            || bounds[2] - bounds[0] <= 0.01
            || bounds[3] - bounds[1] <= 0.01
            || mesh_contacts.len() > MAX_WHEEL_CONTACTS
            || mesh_contacts.iter().any(|p| {
                !p.is_finite()
                    || p.y < -0.0001
                    || p.x < bounds[0] - 0.0001
                    || p.x > bounds[2] + 0.0001
                    || p.z < bounds[1] - 0.0001
                    || p.z > bounds[3] + 0.0001
            })
        {
            return None;
        }
        Some(Self::from_valid_bounds(bounds, mesh_contacts))
    }

    fn from_valid_bounds(bounds: [f32; 4], mesh_contacts: &[Vector3]) -> Self {
        let mut contacts = Vec::with_capacity(mesh_contacts.len() + 9);
        for z in [bounds[1], (bounds[1] + bounds[3]) * 0.5, bounds[3]] {
            for x in [bounds[0], (bounds[0] + bounds[2]) * 0.5, bounds[2]] {
                contacts.push(Vector3::new(x, 0.0, z));
            }
        }
        for &point in mesh_contacts {
            if !contacts.contains(&point) {
                contacts.push(point);
            }
        }
        // The nine grid contacts include the four bound corners the plane fit samples.
        let reach_m = contacts
            .iter()
            .map(|point| point.length())
            .fold(0.0, f32::max);
        Self {
            bounds,
            contacts,
            reach_m,
        }
    }
}

/// Aligns an existing horizontal model heading to a nonvertical, upward surface normal.
pub(crate) fn ground_vehicle_basis(heading: Vector3, normal: Vector3) -> [Vector3; 3] {
    let z = Vector3::new(
        heading.x,
        -(normal.x * heading.x + normal.z * heading.z) / normal.y,
        heading.z,
    )
    .normalized();
    let x = normal.cross(z).normalized();
    [x, z.cross(x).normalized(), z]
}

fn horizontal_heading(heading: Vector3) -> Vector3 {
    let heading = Vector3::new(heading.x, 0.0, heading.z);
    if heading.length_squared() > 1e-6 {
        heading.normalized()
    } else {
        Vector3::BACK
    }
}

/// Fits cross/longitudinal grades over the whole footprint, then solves the minimum height
/// satisfying every contact at its final rotated XZ. No allocations or query-time mesh work.
pub(crate) fn vehicle_support_pose(
    support: &VehicleGroundSupport,
    position: Vector2,
    heading: Vector3,
    mut height: impl FnMut(Vector2) -> f32,
) -> (f32, [Vector3; 3]) {
    let z = horizontal_heading(heading);
    let x = Vector3::UP.cross(z);
    let xz = |offset: Vector3| position + Vector2::new(offset.x, offset.z);
    let [left, front, right, rear] = support.bounds;
    let fl = height(xz(x * left + z * front));
    let fr = height(xz(x * right + z * front));
    let rl = height(xz(x * left + z * rear));
    let rr = height(xz(x * right + z * rear));
    // Least-squares plane through the four rectangular support samples. Unlike a centre-face
    // normal, these secants transition over the vehicle's length and width at a grade break.
    let cross_grade = ((fr - fl) + (rr - rl)) / (2.0 * (right - left));
    let long_grade = ((rl - fl) + (rr - fr)) / (2.0 * (rear - front));
    let normal = (Vector3::UP - x * cross_grade - z * long_grade).normalized();
    let basis = ground_vehicle_basis(z, normal);
    let mut support_y = f32::NEG_INFINITY;
    for point in &support.contacts {
        let offset = basis[0] * point.x + basis[1] * point.y + basis[2] * point.z;
        support_y = support_y.max(height(xz(offset)) - offset.y);
    }
    (support_y + VEHICLE_SURFACE_CLEARANCE_M, basis)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn footprint_plane_fit_preserves_yaw_and_grade_for_asymmetric_models() {
        let support =
            VehicleGroundSupport::new([-1.0, -3.0, 1.2, 2.0], &[Vector3::new(0.7, 0.0, -2.8)])
                .unwrap();
        for sx in [-0.3, 0.0, 0.3] {
            for sz in [-0.4, 0.0, 0.4] {
                for yaw in [0.0_f32, 0.5, 1.5, 3.2, 4.7] {
                    let heading = Vector3::new(yaw.sin(), 0.0, yaw.cos());
                    let (y, basis) = vehicle_support_pose(&support, Vector2::ZERO, heading, |p| {
                        sx * p.x + sz * p.y
                    });
                    assert!(basis[1].distance_to(Vector3::new(-sx, 1.0, -sz).normalized()) < 1e-5);
                    assert!(
                        Vector2::new(basis[2].x, basis[2].z)
                            .normalized()
                            .distance_to(Vector2::new(heading.x, heading.z))
                            < 1e-5
                    );
                    for p in &support.contacts {
                        let p = basis[0] * p.x + basis[1] * p.y + basis[2] * p.z;
                        assert!((y + p.y - sx * p.x - sz * p.z - 0.02).abs() < 1e-5);
                    }
                }
            }
        }
        assert!(
            VehicleGroundSupport::new([-1.0, -2.0, 1.0, 2.0], &[Vector3::new(3.0, 0.0, 0.0)])
                .is_none()
        );
        assert!(VehicleGroundSupport::new([0.0; 4], &[]).is_none());
    }

    #[test]
    fn mirrored_road_apron_pad_transitions_keep_all_contacts_supported() {
        let support = VehicleGroundSupport::default();
        for side in [-1.0, 1.0] {
            for direction in [-1.0, 1.0] {
                for rise in [-1.0, 1.0] {
                    for i in -100..200 {
                        let position = Vector2::new(0.0, side * i as f32 * 0.05);
                        let ground = |p: Vector2| {
                            let t = (side * p.y / 2.0).clamp(0.0, 1.0);
                            0.2 * p.x * (1.0 - t) + rise * t
                        };
                        let (y, basis) = vehicle_support_pose(
                            &support,
                            position,
                            Vector3::new(0.0, 0.0, side * direction),
                            ground,
                        );
                        let mut closest = f32::INFINITY;
                        for point in &support.contacts {
                            let offset =
                                basis[0] * point.x + basis[1] * point.y + basis[2] * point.z;
                            let clearance =
                                y + offset.y - ground(position + Vector2::new(offset.x, offset.z));
                            assert!(
                                clearance >= 0.0199,
                                "side={side} direction={direction} i={i} clearance={clearance}"
                            );
                            closest = closest.min(clearance);
                        }
                        assert!((closest - 0.02).abs() < 0.0001);
                        assert!(basis[0].cross(basis[1]).distance_to(basis[2]) < 1e-5);
                    }
                }
            }
        }
    }
}
