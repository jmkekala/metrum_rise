// SPDX-License-Identifier: GPL-3.0-or-later

//! Derivation of deterministic flat support footprints from building assets.

use super::geometry::{
    SITE_POINT_EPS_SQUARED_M2, convex_hull_from_sorted_points, signed_polygon_area, site_radius_m,
};
use super::model::{BuildingSiteClient, BuildingSiteSurfaceClient};
use crate::assets::{Anchor, AnchorType, AssetManifest, MeshPart};
use crate::simulation::buildings::allocator::entrance::{
    building_local_xz_basis, building_local_xz_pos,
};
use crate::simulation::buildings::allocator::geometry::front_gap_at;
use crate::simulation::buildings::allocator::{Building, BuildingAllocator};
use crate::simulation::parking::validation::ProofClass;
use crate::simulation::zoning::ParcelGeometry;
use godot::prelude::Vector2;
use rayon::prelude::*;

const DEFAULT_ANCHOR_FORWARD: [f32; 3] = [0.0, 0.0, 1.0];
const BUILDING_SITE_ACCESS_SUPPORT_MARGIN_M: f32 = 0.25;
pub(super) const BUILDING_SITE_ROAD_ACCESS_CLEARANCE_M: f32 = 1.0;
const BUILDING_SITE_ENTRANCE_SUPPORT_WIDTH_M: f32 = 2.0;
const BUILDING_SITE_ENTRANCE_SUPPORT_LENGTH_M: f32 = 2.0;
// Keep room between a level yard and road/neighbor/terrain boundaries. Mesh support
// remains authoritative; this reservation applies to authored yard support only.
const BUILDING_SITE_LOT_TIE_IN_WIDTH_M: f32 = 2.0;
// Paving drawn this close to the lot's front line reaches it: the asset editor places points by
// hand, and authored driveways stop a couple of centimetres short of the line.
const LOT_LINE_EPS_M: f32 = 0.25;
// How far paving run on to the road reaches past the sidewalk's outer edge, under the road's own
// surface, so no sliver of grass shows at the seam.
const APRON_TUCK_M: f32 = 0.1;

#[derive(Clone, Copy)]
struct LocalLotSupport {
    half_width: f32,
    half_depth: f32,
    frontage_dir: Vector2,
}

impl LocalLotSupport {
    fn clamp_point(self, point: Vector2) -> Vector2 {
        Vector2::new(
            point.x.clamp(-self.half_width, self.half_width),
            point.y.clamp(-self.half_depth, self.half_depth),
        )
    }

    fn clamp_road_access_point(self, point: Vector2) -> Vector2 {
        let point = self.clamp_point(point);
        if self.frontage_dir.length_squared() <= f32::EPSILON {
            return point;
        }
        let frontage_dir = self.frontage_dir.normalized();
        let front_limit = frontage_projection_limit(frontage_dir, self.half_width, self.half_depth);
        let clearance = BUILDING_SITE_ROAD_ACCESS_CLEARANCE_M.min(front_limit.max(0.0) * 0.5);
        let support_limit = front_limit - clearance;
        let projection = frontage_projection(point, frontage_dir);
        if projection <= support_limit {
            return point;
        }
        self.clamp_point(point - frontage_dir * (projection - support_limit))
    }
}

impl BuildingAllocator {
    /// Replaces derived sites after an authoritative asset-pack refresh, invalidating old and new ground.
    pub(crate) fn refresh_building_sites_after_asset_reload(&mut self, zone_cell_m: f32) {
        if self.buildings.is_empty() {
            return;
        }
        // Explicit whole-catalog reload: all buildings may have changed asset geometry.
        for idx in 0..self.building_sites.len() {
            self.record_building_site_change(idx, self.site_change(idx));
        }
        self.rebuild_building_site_clients(zone_cell_m);
        for idx in 0..self.building_sites.len() {
            self.record_building_site_change(idx, self.site_change(idx));
        }
        self.bump_building_ref_revision();
        self.entrances_dirty = true;
        // Capacities and flat sizes come from the catalog; the vacancy list itself is unchanged.
        self.rebuild_admission_order();
    }

    pub(crate) fn rebuild_building_site_clients(&mut self, zone_cell_m: f32) {
        // Filled in place with spare rows, so the first building appended after a load, whose
        // rebuild sized the clients exactly, does not copy them (`SIM-02-K`).
        let mut old = std::mem::take(&mut self.building_sites);
        let mut sites = Vec::new();
        crate::utils::storage::reserve_rows(&mut sites, self.buildings.len());
        // Main-thread index repair and asset reloads reach here outside any pool (CODE-17).
        crate::thread_pools::install(|| {
            self.buildings
                .par_iter()
                .map(|building| self.derive_building_site_client(building, zone_cell_m))
                .collect_into_vec(&mut sites)
        });
        // A site whose ramp inputs are unchanged keeps its ramps (`TERRAIN-78`); the others
        // resolve at the next publication. O(sites x corners).
        for (idx, site) in sites.iter_mut().enumerate() {
            if !old.get_mut(idx).is_some_and(|old| carry_ramps(old, site)) {
                let handle = self.building_handles.handle(idx);
                if !handle.is_none() {
                    self.ramp_pending.push(handle);
                }
            }
        }
        self.building_sites = sites;
        self.site_cells.rebuild(&self.building_sites);
        self.recompute_max_site_radius_m();
    }

    pub(crate) fn rebuild_building_site_client(&mut self, building_idx: usize, zone_cell_m: f32) {
        if building_idx >= self.buildings.len() {
            return;
        }
        if self.building_sites.len() != self.buildings.len() {
            self.rebuild_building_site_clients(zone_cell_m);
        } else {
            // The old client's radius and cell entries as it was indexed, before its ramps
            // move to the new client: without them its bounds and radius are not the indexed
            // ones (`TERRAIN-78` round R1c).
            let previous = site_radius_m(&self.building_sites[building_idx]);
            self.site_cells
                .remove(building_idx, &self.building_sites[building_idx]);
            let mut client =
                self.derive_building_site_client(&self.buildings[building_idx], zone_cell_m);
            if !carry_ramps(&mut self.building_sites[building_idx], &mut client) {
                let handle = self.building_handles.handle(building_idx);
                if !handle.is_none() {
                    self.ramp_pending.push(handle);
                }
            }
            let radius_m = site_radius_m(&client);
            self.site_cells.insert(building_idx, &client);
            self.building_sites[building_idx] = client;
            self.update_site_radius(Some(previous), Some(radius_m));
        }
    }

    pub(crate) fn push_building_site_client(&mut self, building_idx: usize, zone_cell_m: f32) {
        if self.building_sites.len() == building_idx {
            let client =
                self.derive_building_site_client(&self.buildings[building_idx], zone_cell_m);
            let radius = site_radius_m(&client);
            self.push_site_client(client);
            self.update_site_radius(None, Some(radius));
        } else {
            self.rebuild_building_site_clients(zone_cell_m);
        }
    }

    /// Removes the swapped building's site record and preserves the exact spatial-query radius.
    pub(crate) fn remove_building_site_client(&mut self, building_idx: usize) {
        let Some(site) = self.building_sites.get(building_idx) else {
            return;
        };
        let radius = site_radius_m(site);
        self.site_cells.remove(building_idx, site);
        let last = self.building_sites.len() - 1;
        if building_idx != last {
            self.site_cells
                .rename(last, building_idx, &self.building_sites[last]);
        }
        self.building_sites.swap_remove(building_idx);
        self.update_site_radius(Some(radius), None);
    }

    /// Appends a site client and indexes it; the caller keeps the radius maximum.
    pub(crate) fn push_site_client(&mut self, client: BuildingSiteClient) {
        self.site_cells.insert(self.building_sites.len(), &client);
        self.building_sites.push(client);
    }

    /// Undoes [`Self::remove_building_site_client`] from its journal: `removed` back at
    /// `building_idx`, and `moved`, the site its swap-remove brought there, back at the end.
    /// The caller recomputes the radius maximum.
    pub(crate) fn restore_removed_site_client(
        &mut self,
        building_idx: usize,
        removed: BuildingSiteClient,
        moved: Option<BuildingSiteClient>,
    ) {
        let Some(moved) = moved else {
            self.push_site_client(removed);
            return;
        };
        self.site_cells
            .remove(building_idx, &self.building_sites[building_idx]);
        self.push_site_client(moved);
        self.site_cells.insert(building_idx, &removed);
        self.building_sites[building_idx] = removed;
    }

    /// Indexes the site clients again (the cells and the radius maximum) after a test edited
    /// them in place.
    #[cfg(test)]
    pub(crate) fn reindex_site_clients(&mut self) {
        self.site_cells.rebuild(&self.building_sites);
        self.recompute_max_site_radius_m();
    }

    // A tied maximum survives local replacement/removal. Only losing its last owner
    // needs the existing O(site vertices) reduction; ordinary updates are O(local vertices).
    pub(super) fn update_site_radius(&mut self, previous: Option<f32>, current: Option<f32>) {
        if previous == Some(self.max_site_radius_m) {
            self.max_site_radius_count -= 1;
        }
        if let Some(radius) = current {
            if radius > self.max_site_radius_m {
                self.max_site_radius_m = radius;
                self.max_site_radius_count = 1;
            } else if radius == self.max_site_radius_m {
                self.max_site_radius_count += 1;
            }
        }
        if self.max_site_radius_count == 0 {
            self.recompute_max_site_radius_m();
        }
    }

    pub(crate) fn recompute_max_site_radius_m(&mut self) {
        // Main-thread site edits reach here outside any pool (CODE-17).
        (self.max_site_radius_m, self.max_site_radius_count) = crate::thread_pools::install(|| {
            self.building_sites
                .par_iter()
                .with_min_len(4_096)
                .map(|site| (site_radius_m(site), 1))
                .reduce(
                    || (0.0, 0),
                    |a, b| {
                        if a.0 == b.0 {
                            (a.0, a.1 + b.1)
                        } else if a.0 > b.0 {
                            a
                        } else {
                            b
                        }
                    },
                )
        });
    }

    pub(super) fn derive_building_site_client(
        &self,
        building: &Building,
        zone_cell_m: f32,
    ) -> BuildingSiteClient {
        let frontage_forward = self
            .registry
            .get(&building.asset_id)
            .map(|entry| entry.manifest.building_frontage_forward())
            .unwrap_or(DEFAULT_ANCHOR_FORWARD);
        let (basis_x, basis_z) = building_local_xz_basis(building.facing_dir, frontage_forward);
        let center = Vector2::new(building.center_x, building.center_y);
        let lot_half_width = building.width_cells as f32 * zone_cell_m * 0.5;
        let lot_half_depth = building.depth_cells as f32 * zone_cell_m * 0.5;
        let lot_footprint_world = [
            center + basis_x * -lot_half_width + basis_z * -lot_half_depth,
            center + basis_x * -lot_half_width + basis_z * lot_half_depth,
            center + basis_x * lot_half_width + basis_z * lot_half_depth,
            center + basis_x * lot_half_width + basis_z * -lot_half_depth,
        ];
        let footprint_world = self.required_flat_support_footprint_world(
            &building.asset_id,
            center,
            building.facing_dir,
            building.width_cells as usize,
            building.depth_cells as usize,
            zone_cell_m,
        );
        let surfaces = self
            .registry
            .get(&building.asset_id)
            .map(|entry| {
                let front_dir = asset_frontage_dir_local(&entry.manifest);
                let front_limit =
                    frontage_projection_limit(front_dir, lot_half_width, lot_half_depth);
                let lot_front = center + building.facing_dir * lot_half_depth;
                entry
                    .manifest
                    .site_surfaces
                    .iter()
                    .map(|surface| BuildingSiteSurfaceClient {
                        material: surface.material,
                        setback: surface.setback,
                        name: surface.name.clone(),
                        vertices_world: surface
                            .vertices
                            .iter()
                            .map(|vertex| {
                                let world = building_local_xz_pos(
                                    building,
                                    [vertex[0], 0.0, vertex[1]],
                                    frontage_forward,
                                );
                                let local = Vector2::new(vertex[0], vertex[1]);
                                if frontage_projection(local, front_dir)
                                    < front_limit - LOT_LINE_EPS_M
                                {
                                    return world;
                                }
                                // Paving drawn to the lot line runs on across the verge a
                                // curve leaves between the line and the road.
                                let s = (world - lot_front).dot(building.facing_dir.orthogonal())
                                    / lot_half_width.max(f32::EPSILON);
                                let gap = front_gap_at(building.front_gap_m, s.clamp(-1.5, 1.5));
                                if gap <= 0.0 {
                                    return world;
                                }
                                world + building.facing_dir * (gap + APRON_TUCK_M)
                            })
                            .collect(),
                    })
                    .collect()
            })
            .unwrap_or_default();

        // The same wall rectangles the yard hedge plan keeps off, placed in the world.
        let to_world = |[a, b]: [[f32; 2]; 2]| {
            [[a[0], a[1]], [a[0], b[1]], [b[0], b[1]], [b[0], a[1]]]
                .map(|[x, z]| building_local_xz_pos(building, [x, 0.0, z], frontage_forward))
        };
        let parts = self
            .registry
            .get(&building.asset_id)
            .map_or(&[][..], |entry| &entry.manifest.mesh_parts[..]);
        let structure_world = parts
            .iter()
            .filter_map(crate::assets::asset::structure_footprint)
            .map(to_world)
            .collect();
        // Each vehicle class meets those walls less the passages it fits through (`PARK-19`).
        // O(parts × P²) for P passages per part, once per derivation.
        let vehicle_structure_world = parts.iter().any(|part| !part.passages.is_empty()).then(|| {
            Box::new(ProofClass::ALL.map(|class| {
                let mut local = Vec::new();
                for part in parts {
                    crate::assets::asset::passage::class_structure_footprints(
                        part,
                        class.proof().clear_height,
                        &mut local,
                    );
                }
                local.into_iter().map(to_world).collect()
            }))
        });

        let planting_world = self
            .registry
            .get(&building.asset_id)
            .and_then(|entry| entry.manifest.building.as_ref())
            .map(|data| {
                data.yard_planting
                    .iter()
                    .map(|area| {
                        area.vertices
                            .iter()
                            .map(|&[x, z]| {
                                building_local_xz_pos(building, [x, 0.0, z], frontage_forward)
                            })
                            .collect()
                    })
                    .collect()
            })
            .unwrap_or_default();

        BuildingSiteClient {
            footprint_world,
            lot_footprint_world,
            support_height_m: building.support_height_m,
            surfaces,
            structure_world,
            vehicle_structure_world,
            planting_world,
            front_dir: building.facing_dir,
            corner_side: self
                .registry
                .get(&building.asset_id)
                .and_then(|entry| entry.manifest.building.as_ref())
                .and_then(|data| data.corner_side),
            ramps: Default::default(),
        }
    }

    /// Whether `test` holds for one of the wall rectangles of `asset_id` standing at `center`
    /// facing `facing_dir`: the structure footprints
    /// ([`crate::assets::asset::structure_footprint`], what the yard hedge plan and parking keep
    /// off) as world XZ corners, in mesh part order,
    /// stopping at the first that passes. The rule that walls never stand on a road (`ZONE-16`,
    /// rule 2) tests them against the compiled road. A corner asset's walls (`ZONE-15`) are
    /// tested less the corner cut at its street corner: the triangle whose legs run
    /// [`SIDEWALK_CORNER_RADIUS_M`] along the front and side lines of its lot, `lot_m` (width
    /// and depth) centred on `center`, where the junction's sidewalk rounds the corner; such a
    /// wall is a polygon of up to five corners. O(mesh parts), allocation-free.
    pub(crate) fn any_wall_world(
        &self,
        asset_id: &str,
        center: Vector2,
        facing_dir: Vector2,
        lot_m: Vector2,
        mut test: impl FnMut(&[[f64; 2]]) -> bool,
    ) -> bool {
        let Some(entry) = self.registry.get(asset_id) else {
            return false;
        };
        let frontage_forward = entry.manifest.building_frontage_forward();
        let (basis_x, basis_z) = building_local_xz_basis(facing_dir, frontage_forward);
        let cut = entry
            .manifest
            .building
            .as_ref()
            .and_then(|building| building.corner_side)
            .map(|hand| StreetCornerCut::new(center, facing_dir, lot_m, hand));
        entry
            .manifest
            .mesh_parts
            .iter()
            .filter_map(crate::assets::asset::structure_footprint)
            .any(|[a, b]| {
                let wall =
                    [[a[0], a[1]], [a[0], b[1]], [b[0], b[1]], [b[0], a[1]]].map(|[x, z]| {
                        let p = center + basis_x * x + basis_z * z;
                        [f64::from(p.x), f64::from(p.y)]
                    });
                match cut {
                    None => test(&wall),
                    Some(cut) => {
                        let (polygon, len) = cut.clip(&wall);
                        len >= 3 && test(&polygon[..len])
                    }
                }
            })
    }

    pub(crate) fn required_flat_support_footprint_world(
        &self,
        asset_id: &str,
        center: Vector2,
        facing_dir: Vector2,
        width_cells: usize,
        depth_cells: usize,
        zone_cell_m: f32,
    ) -> Vec<Vector2> {
        let lot_half_width = width_cells as f32 * zone_cell_m * 0.5;
        let lot_half_depth = depth_cells as f32 * zone_cell_m * 0.5;
        let frontage_forward = self
            .registry
            .get(asset_id)
            .map(|entry| entry.manifest.building_frontage_forward())
            .unwrap_or(DEFAULT_ANCHOR_FORWARD);
        let (basis_x, basis_z) = building_local_xz_basis(facing_dir, frontage_forward);
        let footprint_local = self
            .registry
            .get(asset_id)
            .map(|entry| {
                required_flat_support_footprint_local(
                    &entry.manifest,
                    lot_half_width,
                    lot_half_depth,
                )
            })
            .unwrap_or_else(|| lot_footprint_local(lot_half_width, lot_half_depth));
        footprint_local
            .into_iter()
            .map(|point| center + basis_x * point.x + basis_z * point.y)
            .collect()
    }
}

// Moves `old`'s ramps to `new` when what they are resolved from (the footprint, the lot, the
// front and side directions, the support height and the setback surfaces, `BUILD-05`) is
// bitwise unchanged, so the site holds them until its publication. Returns whether they were
// unchanged.
fn carry_ramps(old: &mut BuildingSiteClient, new: &mut BuildingSiteClient) -> bool {
    fn setbacks(site: &BuildingSiteClient) -> impl Iterator<Item = &Vec<Vector2>> {
        let surfaces = site.surfaces.iter().filter(|surface| surface.setback);
        surfaces.map(|surface| &surface.vertices_world)
    }
    let same = old.footprint_world == new.footprint_world
        && old.lot_footprint_world == new.lot_footprint_world
        && old.front_dir == new.front_dir
        && old.corner_side == new.corner_side
        && old.support_height_m == new.support_height_m
        && setbacks(old).eq(setbacks(new));
    if same {
        new.ramps = std::mem::take(&mut old.ramps);
    }
    same
}

pub(super) fn required_flat_support_footprint_local(
    manifest: &AssetManifest,
    lot_half_width: f32,
    lot_half_depth: f32,
) -> Vec<Vector2> {
    let lot = LocalLotSupport {
        half_width: lot_half_width,
        half_depth: lot_half_depth,
        frontage_dir: asset_frontage_dir_local(manifest),
    };
    let mut points = Vec::new();
    for part in &manifest.mesh_parts {
        append_mesh_part_support_points(part, lot, &mut points);
    }
    for anchor in &manifest.anchors {
        append_anchor_support_points(anchor, lot, &mut points);
    }
    // Authored paving expands the existing support hull into a level, usable yard.
    // Its lot-edge strips remain terrain-owned transitions, not a flat road seam. A drive or walk
    // across a lawn setback (`BUILD-05`) is paving on graded ground: its ramp, not the pad.
    let inset = lot_support_inset_m(lot_half_width, lot_half_depth);
    let yard_lot = LocalLotSupport {
        half_width: lot_half_width - inset,
        half_depth: lot_half_depth - inset,
        ..lot
    };
    for surface in manifest.site_surfaces.iter().filter(|surface| !surface.setback) {
        points.extend(
            surface
                .vertices
                .iter()
                .map(|p| yard_lot.clamp_point(Vector2::new(p[0], p[1]))),
        );
    }
    if points.is_empty() {
        return default_support_footprint_local(lot_half_width, lot_half_depth);
    }

    points.sort_by(|left, right| {
        left.x
            .total_cmp(&right.x)
            .then_with(|| left.y.total_cmp(&right.y))
    });
    points.dedup_by(|left, right| left.distance_squared_to(*right) <= SITE_POINT_EPS_SQUARED_M2);
    let mut hull = convex_hull_from_sorted_points(points);
    if hull.len() < 3 || signed_polygon_area(&hull).abs() <= SITE_POINT_EPS_SQUARED_M2 {
        hull = default_support_footprint_local(lot_half_width, lot_half_depth);
    }
    if signed_polygon_area(&hull) < 0.0 {
        hull.reverse();
    }
    hull
}

fn asset_frontage_dir_local(manifest: &AssetManifest) -> Vector2 {
    let front = manifest.building_frontage_forward();
    let front = Vector2::new(front[0], front[2]);
    if front.length_squared() > f32::EPSILON {
        front.normalized()
    } else {
        Vector2::new(DEFAULT_ANCHOR_FORWARD[0], DEFAULT_ANCHOR_FORWARD[2])
    }
}

fn append_mesh_part_support_points(
    part: &MeshPart,
    lot: LocalLotSupport,
    points: &mut Vec<Vector2>,
) {
    // Runtime pack loading requires actual mesh bounds. Meshless simulation fixtures
    // can still describe their support through yard regions and entrance landings.
    let Some([min, max]) = part.imported_bounds else {
        return;
    };
    let transform = part.local_transform();
    for (x, z) in [
        (min[0], min[2]),
        (min[0], max[2]),
        (max[0], max[2]),
        (max[0], min[2]),
    ] {
        let point = transform.transform_point3(glam::Vec3::new(x, 0.0, z));
        points.push(lot.clamp_point(Vector2::new(point.x, point.z)));
    }
}

fn append_anchor_support_points(anchor: &Anchor, lot: LocalLotSupport, points: &mut Vec<Vector2>) {
    match anchor.anchor_type {
        AnchorType::Entrance => append_oriented_support_rect(
            anchor.position,
            anchor.forward,
            anchor
                .width_m
                .unwrap_or(BUILDING_SITE_ENTRANCE_SUPPORT_WIDTH_M),
            BUILDING_SITE_ENTRANCE_SUPPORT_LENGTH_M,
            BUILDING_SITE_ACCESS_SUPPORT_MARGIN_M,
            lot,
            points,
        ),
        AnchorType::Driveway | AnchorType::Parking | AnchorType::LoadingBay => {}
    }
}

fn append_oriented_support_rect(
    position: [f32; 3],
    forward: [f32; 3],
    width_m: f32,
    length_m: f32,
    margin_m: f32,
    lot: LocalLotSupport,
    points: &mut Vec<Vector2>,
) {
    let forward = Vector2::new(forward[0], forward[2]);
    if forward.length_squared() <= f32::EPSILON {
        return;
    }
    let forward = forward.normalized();
    let side = Vector2::new(-forward.y, forward.x);
    let origin = Vector2::new(position[0], position[2]);
    let half_width = width_m.max(0.0) * 0.5 + margin_m.max(0.0);
    let back = margin_m.max(0.0);
    let front = length_m.max(0.0) + margin_m.max(0.0);
    for point in [
        origin - side * half_width - forward * back,
        origin + side * half_width - forward * back,
        origin + side * half_width + forward * front,
        origin - side * half_width + forward * front,
    ] {
        points.push(lot.clamp_road_access_point(point));
    }
}

pub(super) fn frontage_projection(point: Vector2, frontage_dir: Vector2) -> f32 {
    point.x * frontage_dir.x + point.y * frontage_dir.y
}

pub(super) fn frontage_projection_limit(
    frontage_dir: Vector2,
    lot_half_width: f32,
    lot_half_depth: f32,
) -> f32 {
    frontage_dir.x.abs() * lot_half_width + frontage_dir.y.abs() * lot_half_depth
}

fn default_support_footprint_local(lot_half_width: f32, lot_half_depth: f32) -> Vec<Vector2> {
    let inset = lot_support_inset_m(lot_half_width, lot_half_depth);
    lot_footprint_local(lot_half_width - inset, lot_half_depth - inset)
}

/// Uses the selected parcel interior as a level pad, reserving the shared lot-edge grading strip.
/// Its dimensions and orientation depend only on parcel geometry, never on installed assets.
pub(crate) fn zoning_support_footprint(geometry: &ParcelGeometry) -> [Vector2; 4] {
    let inset = lot_support_inset_m(geometry.frontage_m * 0.5, geometry.depth_m * 0.5);
    let along = geometry.tangent * inset;
    let inward = geometry.normal * inset;
    [
        geometry.corners[0] + along + inward,
        geometry.corners[1] - along + inward,
        geometry.corners[2] - along - inward,
        geometry.corners[3] + along - inward,
    ]
}

pub(super) fn lot_support_inset_m(lot_half_width: f32, lot_half_depth: f32) -> f32 {
    BUILDING_SITE_LOT_TIE_IN_WIDTH_M
        .min(lot_half_width.max(0.0) * 0.5)
        .min(lot_half_depth.max(0.0) * 0.5)
}

fn lot_footprint_local(lot_half_width: f32, lot_half_depth: f32) -> Vec<Vector2> {
    vec![
        Vector2::new(-lot_half_width, -lot_half_depth),
        Vector2::new(-lot_half_width, lot_half_depth),
        Vector2::new(lot_half_width, lot_half_depth),
        Vector2::new(lot_half_width, -lot_half_depth),
    ]
}

// The corner cut of a corner asset's street corner (`ZONE-15`): a wall keeps the points `p` of
// its lot with `(corner - p) · side + (corner - p) · front >= leg`, the far side of the cut's
// hypotenuse. The junction's sidewalk rounding (radius `SIDEWALK_CORNER_RADIUS_M`) lies wholly
// inside the cut, touching its hypotenuse only at its ends.
#[derive(Clone, Copy)]
struct StreetCornerCut {
    corner: [f64; 2],
    // Unit vectors from the lot toward its side street and its front street.
    side: [f64; 2],
    front: [f64; 2],
    leg: f64,
}

impl StreetCornerCut {
    fn new(
        center: Vector2,
        facing_dir: Vector2,
        lot_m: Vector2,
        hand: crate::assets::CornerSide,
    ) -> Self {
        let front = if facing_dir.length_squared() > 1e-12 {
            facing_dir.normalized()
        } else {
            Vector2::new(0.0, 1.0)
        };
        // The asset's +X for a +Z frontage, as `building_local_xz_basis` turns it.
        let right = Vector2::new(front.y, -front.x);
        let side = match hand {
            crate::assets::CornerSide::Right => right,
            crate::assets::CornerSide::Left => -right,
        };
        let corner = center + side * (lot_m.x * 0.5) + front * (lot_m.y * 0.5);
        let f64v = |v: Vector2| [f64::from(v.x), f64::from(v.y)];
        Self {
            corner: f64v(corner),
            side: f64v(side),
            front: f64v(front),
            leg: crate::simulation::network::roadbed::SIDEWALK_CORNER_RADIUS_M,
        }
    }

    // Signed distance beyond the hypotenuse, in units of the legs' sum: >= 0 is kept.
    fn beyond(self, p: [f64; 2]) -> f64 {
        let d = [self.corner[0] - p[0], self.corner[1] - p[1]];
        d[0] * (self.side[0] + self.front[0]) + d[1] * (self.side[1] + self.front[1]) - self.leg
    }

    // `wall` clipped to the kept half-plane (one Sutherland-Hodgman pass): its corners and
    // their count, at most five for a convex quadrilateral.
    fn clip(self, wall: &[[f64; 2]; 4]) -> ([[f64; 2]; 5], usize) {
        let mut out = [[0.0; 2]; 5];
        let mut len = 0;
        for i in 0..4 {
            let (a, b) = (wall[i], wall[(i + 1) % 4]);
            let (da, db) = (self.beyond(a), self.beyond(b));
            if da >= 0.0 {
                out[len] = a;
                len += 1;
            }
            if (da >= 0.0) != (db >= 0.0) {
                let t = da / (da - db);
                out[len] = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
                len += 1;
            }
        }
        (out, len)
    }
}
