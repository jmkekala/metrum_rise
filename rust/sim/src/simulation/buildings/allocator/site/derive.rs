// SPDX-License-Identifier: GPL-3.0-or-later

//! Derivation of deterministic flat support footprints from building assets.

use super::geometry::{
    SITE_POINT_EPS_SQUARED_M2, convex_hull_from_sorted_points, signed_polygon_area, site_radius_m,
};
use super::model::{BuildingSiteClient, BuildingSiteSurfaceClient};
use crate::assets::{
    Anchor, AnchorType, AssetManifest, MeshPart, SiteSurface, SiteSurfaceMaterial,
};
use crate::simulation::buildings::allocator::entrance::{
    building_local_xz_basis, building_local_xz_pos,
};
use crate::simulation::buildings::allocator::geometry::front_gap_at;
use crate::simulation::buildings::allocator::site_source::{LotRect, Site};
use crate::simulation::buildings::allocator::{Building, BuildingAllocator};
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

/// The front line of a building's lot, where its paving runs on across the verge a curve leaves
/// between the line and the road (`Building::front_gap_m`): what the drawn surfaces and, on a
/// turning circle's rim, the border's opening read.
pub(crate) struct ApronFront {
    // The asset's frontage direction and the lot's reach along it, asset-local.
    dir: Vector2,
    limit: f32,
    // The front line's world centre and half its run.
    centre: Vector2,
    half_width: f32,
}

impl ApronFront {
    /// The front line of `building`'s `lot`, its site `site`. O(1).
    pub(crate) fn of(building: &Building, site: &Site<'_>, lot: LotRect, zone_cell_m: f32) -> Self {
        let dir = asset_frontage_dir_local(&site.asset.manifest);
        let center = Vector2::new(building.center_x, building.center_y);
        let front = site.world_front(zone_cell_m, center, building.facing_dir);
        Self {
            dir,
            limit: lot.reach([dir.x, dir.y]),
            centre: front.front,
            half_width: front.half_width,
        }
    }

    /// How far a paving vertex at asset-local `local`, in the world `world`, runs on along the
    /// facing direction: over the verge before it when it is drawn to the lot line. `None` for
    /// any other vertex and where there is no verge. O(1).
    pub(crate) fn past_line_m(
        &self,
        building: &Building,
        local: [f32; 2],
        world: Vector2,
    ) -> Option<f32> {
        if frontage_projection(Vector2::new(local[0], local[1]), self.dir)
            < self.limit - LOT_LINE_EPS_M
        {
            return None;
        }
        let s = (world - self.centre).dot(building.facing_dir.orthogonal())
            / self.half_width.max(f32::EPSILON);
        let gap = front_gap_at(building.front_gap_m, s.clamp(-1.5, 1.5));
        (gap > 0.0).then_some(gap + APRON_TUCK_M)
    }
}

// The lot a support point is kept in, asset-local, with the asset's frontage direction.
#[derive(Clone, Copy)]
struct LocalLotSupport {
    lot: LotRect,
    frontage_dir: Vector2,
}

impl LocalLotSupport {
    fn clamp_point(self, point: Vector2) -> Vector2 {
        let [x, z] = self.lot.clamp([point.x, point.y]);
        Vector2::new(x, z)
    }

    fn clamp_road_access_point(self, point: Vector2) -> Vector2 {
        let point = self.clamp_point(point);
        if self.frontage_dir.length_squared() <= f32::EPSILON {
            return point;
        }
        let frontage_dir = self.frontage_dir.normalized();
        let front_limit = self.lot.reach([frontage_dir.x, frontage_dir.y]);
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
    pub fn refresh_building_sites_after_asset_reload(&mut self, zone_cell_m: f32) {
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

    /// Derives the site of every building again, with the cell index and the largest site radius. A
    /// site whose ramp inputs are unchanged keeps its ramps. O(buildings), in parallel.
    pub fn rebuild_building_site_clients(&mut self, zone_cell_m: f32) {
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
    pub fn push_site_client(&mut self, client: BuildingSiteClient) {
        self.site_cells.insert(self.building_sites.len(), &client);
        self.building_sites.push(client);
    }

    /// Undoes [`Self::remove_building_site_client`] from its journal: `removed` back at
    /// `building_idx`, and `moved`, the site its swap-remove brought there, back at the end.
    /// The caller recomputes the radius maximum.
    pub fn restore_removed_site_client(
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
    #[cfg(any(test, feature = "test-support"))]
    pub fn reindex_site_clients(&mut self) {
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

    /// Finds the largest site radius again and how many sites have it. O(buildings), in parallel.
    pub fn recompute_max_site_radius_m(&mut self) {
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
        // The site source (`PARCEL-13` round P13b): every part below is the building's site's.
        // A building whose asset is missing keeps its lot of whole cells and nothing else.
        let site = self.sites().site_of(building);
        let frontage_forward = site
            .as_ref()
            .map(|site| site.asset.manifest.building_frontage_forward())
            .unwrap_or(DEFAULT_ANCHOR_FORWARD);
        let (basis_x, basis_z) = building_local_xz_basis(building.facing_dir, frontage_forward);
        let center = Vector2::new(building.center_x, building.center_y);
        let lot = self.sites().lot_of(building, zone_cell_m);
        let lot_footprint_world = lot
            .corners()
            .map(|[x, z]| center + basis_x * x + basis_z * z);
        let footprint_world =
            Self::support_footprint_world(site.as_ref(), lot, center, building.facing_dir);
        // The verge tuck below measures from the lot's front centre along the front
        // (`Site::world_front`): an authored site's centred lot fronting +Z by its halves, as
        // before; a generated site's recipe rectangle (`docs/parcels.md` section 21.12).
        let surfaces = site
            .as_ref()
            .map(|site| {
                let apron = ApronFront::of(building, site, lot, zone_cell_m);
                let parking = site.asset.manifest.building.as_ref()
                    .is_some_and(|b| b.service_class.as_deref().map(str::trim) == Some("parking"));
                site.surfaces
                    .iter()
                    .map(|surface| BuildingSiteSurfaceClient {
                        material: match surface.material {
                            SiteSurfaceMaterial::Asphalt if parking => SiteSurfaceMaterial::LotAsphalt,
                            material => material,
                        },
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
                                match apron.past_line_m(building, *vertex, world) {
                                    Some(past) => world + building.facing_dir * past,
                                    None => world,
                                }
                            })
                            .collect(),
                    })
                    .collect()
            })
            .unwrap_or_default();

        // The asset's walls (`BUILD-06`), derived once at registration, placed in the world:
        // O(wall points), two allocations.
        let walls = site
            .as_ref()
            .and_then(|site| site.asset.walls.as_deref())
            .map(|walls| {
                Box::new(walls.placed(|[x, z]| {
                    building_local_xz_pos(building, [x, 0.0, z], frontage_forward)
                }))
            });

        let planting_world = site
            .as_ref()
            .map(|site| {
                site.yard_planting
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
            walls,
            planting_world,
            front_dir: building.facing_dir,
            ramps: Default::default(),
            yard: Default::default(),
            outline: None,
            placed: building.parcel_id.is_none(),
        }
    }

    /// Whether `test` holds for one of the wall rectangles of `asset_id` standing at `center`
    /// facing `facing_dir`: the structure footprints
    /// ([`crate::assets::asset::structure_footprint`], what the yard hedge plan and parking keep
    /// off) as world XZ corners, in mesh part order,
    /// stopping at the first that passes. The rule that walls never stand on a road (`ZONE-16`,
    /// rule 2) tests them against the compiled road. O(mesh parts), allocation-free.
    pub fn any_wall_world(
        &self,
        asset_id: &str,
        center: Vector2,
        facing_dir: Vector2,
        mut test: impl FnMut(&[[f64; 2]]) -> bool,
    ) -> bool {
        let Some(entry) = self.registry.get(asset_id) else {
            return false;
        };
        let frontage_forward = entry.manifest.building_frontage_forward();
        let (basis_x, basis_z) = building_local_xz_basis(facing_dir, frontage_forward);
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
                test(&wall)
            })
    }

    /// The level pad of `site` standing at `center` facing `facing_dir`, on its `lot`, in world
    /// XZ ([`support_footprint_local`] placed); without a site (its asset missing) the whole
    /// lot. O(the site's parts + hull).
    pub(crate) fn support_footprint_world(
        site: Option<&Site<'_>>,
        lot: LotRect,
        center: Vector2,
        facing_dir: Vector2,
    ) -> Vec<Vector2> {
        let frontage_forward = site
            .map(|site| site.asset.manifest.building_frontage_forward())
            .unwrap_or(DEFAULT_ANCHOR_FORWARD);
        let (basis_x, basis_z) = building_local_xz_basis(facing_dir, frontage_forward);
        let footprint_local = site.map_or_else(
            || lot.corners().map(|[x, z]| Vector2::new(x, z)).to_vec(),
            |site| {
                support_footprint_local(&site.asset.manifest, &site.anchors, &site.surfaces, lot)
            },
        );
        footprint_local
            .into_iter()
            .map(|point| center + basis_x * point.x + basis_z * point.y)
            .collect()
    }
}

// Moves `old`'s ramps and yard (round YD2) to `new` when what they are resolved from (the
// footprint, the lot, the front and side directions, the support height and the setback
// surfaces, `BUILD-05`) is bitwise unchanged, so the site holds them until its publication.
// Returns whether they were unchanged.
fn carry_ramps(old: &mut BuildingSiteClient, new: &mut BuildingSiteClient) -> bool {
    fn setbacks(site: &BuildingSiteClient) -> impl Iterator<Item = &Vec<Vector2>> {
        let surfaces = site.surfaces.iter().filter(|surface| surface.setback);
        surfaces.map(|surface| &surface.vertices_world)
    }
    let same = old.footprint_world == new.footprint_world
        && old.lot_footprint_world == new.lot_footprint_world
        && old.front_dir == new.front_dir
        && old.support_height_m == new.support_height_m
        && setbacks(old).eq(setbacks(new));
    if same {
        // The same site on the same street (`site/gravel.rs`); derived for a paved one, so none of
        // `new` turns back.
        super::gravel::lay_surfaces(&mut new.surfaces, old.on_gravel(), 0);
        // An identical surface list can still have changed edge kinds or anchors at an
        // asset reload. Its outline is held until the publication resolves those inputs.
        if old.surfaces[..old.surfaces.len() - usize::from(old.yard.surfaces)] == new.surfaces {
            new.outline = old.outline.take();
        }
        new.ramps = std::mem::take(&mut old.ramps);
        // The yard reads the same pad, height and facing (`site/paving.rs`); its land is the
        // building's own, which no re-derivation moves.
        let kept = old.surfaces.len() - usize::from(old.yard.surfaces);
        new.surfaces.extend(old.surfaces.drain(kept..));
        new.yard = std::mem::take(&mut old.yard);
    }
    same
}

/// The level pad of `manifest`'s own authored site on a centred lot of half sides
/// `lot_half_width` by `lot_half_depth`: [`support_footprint_local`] for a reader that holds
/// only an asset document (`metrum-asset`, the site tests).
pub fn required_flat_support_footprint_local(
    manifest: &AssetManifest,
    lot_half_width: f32,
    lot_half_depth: f32,
) -> Vec<Vector2> {
    let lot = LotRect::from_half_size([lot_half_width, lot_half_depth]);
    support_footprint_local(manifest, &manifest.anchors, &manifest.site_surfaces, lot)
}

// The level pad, asset-local: the hull of the building's parts (not the lot's yard props,
// `MeshPart::yard`, which stand on the ground beside it) and its entrance landing, kept in `lot`,
// and its paving kept 2 m inside the lot; `anchors` and `surfaces` are the site's, `manifest`
// gives the building's parts and frontage. O(parts + anchors + surface vertices + hull).
fn support_footprint_local(
    manifest: &AssetManifest,
    anchors: &[Anchor],
    surfaces: &[SiteSurface],
    lot: LotRect,
) -> Vec<Vector2> {
    let support = LocalLotSupport {
        lot,
        frontage_dir: asset_frontage_dir_local(manifest),
    };
    let mut points = Vec::new();
    for part in manifest.mesh_parts.iter().filter(|part| !part.yard) {
        append_mesh_part_support_points(part, support, &mut points);
    }
    for anchor in anchors {
        append_anchor_support_points(anchor, support, &mut points);
    }
    // Authored paving expands the existing support hull into a level, usable yard.
    // Its lot-edge strips remain terrain-owned transitions, not a flat road seam. A drive or walk
    // across a lawn setback (`BUILD-05`) is paving on graded ground: its ramp, not the pad.
    let [lot_half_width, lot_half_depth] = lot.half_size();
    let inset = lot_support_inset_m(lot_half_width, lot_half_depth);
    let yard_lot = LocalLotSupport {
        lot: lot.inset(inset),
        ..support
    };
    for surface in surfaces.iter().filter(|surface| !surface.setback) {
        points.extend(
            surface
                .vertices
                .iter()
                .map(|p| yard_lot.clamp_point(Vector2::new(p[0], p[1]))),
        );
    }
    if points.is_empty() {
        return default_support_footprint_local(lot);
    }

    points.sort_by(|left, right| {
        left.x
            .total_cmp(&right.x)
            .then_with(|| left.y.total_cmp(&right.y))
    });
    points.dedup_by(|left, right| left.distance_squared_to(*right) <= SITE_POINT_EPS_SQUARED_M2);
    let mut hull = convex_hull_from_sorted_points(points);
    if hull.len() < 3 || signed_polygon_area(&hull).abs() <= SITE_POINT_EPS_SQUARED_M2 {
        hull = default_support_footprint_local(lot);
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
        // A loading door is on the wall: the dock in front of it is a generated plot's. A service
        // door has no landing: a generated plot paves its path, an authored site is as authored.
        AnchorType::Driveway
        | AnchorType::Parking
        | AnchorType::LoadingBay
        | AnchorType::LoadingDoor
        | AnchorType::ServiceDoor
        | AnchorType::Helipad
        | AnchorType::AmbulanceBay => {}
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

#[cfg(test)]
pub(super) fn frontage_projection_limit(
    frontage_dir: Vector2,
    lot_half_width: f32,
    lot_half_depth: f32,
) -> f32 {
    frontage_dir.x.abs() * lot_half_width + frontage_dir.y.abs() * lot_half_depth
}

fn default_support_footprint_local(lot: LotRect) -> Vec<Vector2> {
    let [lot_half_width, lot_half_depth] = lot.half_size();
    let inset = lot_support_inset_m(lot_half_width, lot_half_depth);
    let corners = lot.inset(inset).corners();
    corners.map(|[x, z]| Vector2::new(x, z)).to_vec()
}

pub(super) fn lot_support_inset_m(lot_half_width: f32, lot_half_depth: f32) -> f32 {
    BUILDING_SITE_LOT_TIE_IN_WIDTH_M
        .min(lot_half_width.max(0.0) * 0.5)
        .min(lot_half_depth.max(0.0) * 0.5)
}
