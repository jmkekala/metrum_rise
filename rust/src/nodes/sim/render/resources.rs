// SPDX-License-Identifier: GPL-3.0-or-later

//! Authored resource overlay rendering bridge.

use crate::nodes::sim::core::SimCore;
use crate::simulation::agriculture::is_forest;
use crate::simulation::resources::{DepositKind, RESOURCE_RICHNESS_MAX, ResourceDepositSystem};
use crate::utils::point_in_polygon;
use godot::prelude::*;
use rayon::prelude::*;

const POLYGON_OVERLAY_TARGET_CELL_M: f32 = 2.0;
const POLYGON_EMPTY_OVERLAY_SIZE_PX: usize = 2;
const POLYGON_OVERLAY_MIN_SIZE_PX: usize = 16;
const POLYGON_OVERLAY_MAX_SIZE_PX: usize = 4096;
const COAL_PIT_EDGE_FEATHER_M: f32 = 5.0;
const FIELD_OVERLAY_EDGE_FEATHER_M: f32 = 2.0;
// The highest slot one byte holds: 0 is "no field", and later peat fields share this one.
const PEAT_FIELD_MAX_SLOT: usize = 255;
// Normal x, normal z, offset and longest side, in the strip table's order.
const PEAT_STRIP_ROW_LEN: usize = 4;
const POLYGON_MASK_SUPERSAMPLE_AXIS: usize = 2;
const POLYGON_MASK_BUCKET_TARGET_CELL_M: f32 = 64.0;
const POLYGON_MASK_BUCKET_MAX_AXIS: usize = 512;

// One terrain mask of drawn work areas: the sites it holds and the width its edges fade over.
#[derive(Clone, Copy)]
enum WorkAreaMask {
    CoalPit,
    GrainField,
    PeatField,
}

impl WorkAreaMask {
    fn edge_feather_m(self) -> f32 {
        match self {
            Self::CoalPit => COAL_PIT_EDGE_FEATHER_M,
            Self::GrainField | Self::PeatField => FIELD_OVERLAY_EDGE_FEATHER_M,
        }
    }
}

impl SimCore {
    /// Returns the authored richness of every deposit kind as terrain-sized RGBA8 overlay data.
    pub fn get_world_deposit_overlay_data_internal(&self) -> PackedByteArray {
        PackedByteArray::from_iter(deposit_overlay_pixels(
            &self.resource_deposits,
            self.heightmap.width,
            self.heightmap.height,
        ))
    }

    /// Returns the committed coal extraction polygons as a high-resolution L8 pit mask; peat
    /// fields have [`Self::get_peat_field_overlay_data_internal`].
    pub fn get_coal_pit_overlay_data_internal(&self) -> PackedByteArray {
        PackedByteArray::from_iter(self.coverage_pixels(WorkAreaMask::CoalPit))
    }

    /// Returns committed agricultural field polygons as a high-resolution L8 mask.
    pub fn get_agriculture_field_overlay_data_internal(&self) -> PackedByteArray {
        PackedByteArray::from_iter(self.coverage_pixels(WorkAreaMask::GrainField))
    }

    /// Returns committed peat field polygons as a high-resolution RG8 mask: red is the coverage,
    /// green the field's slot in [`Self::get_peat_field_overlay_strip_table_internal`].
    pub fn get_peat_field_overlay_data_internal(&self) -> PackedByteArray {
        PackedByteArray::from(self.peat_field_pixels().as_slice())
    }

    /// Returns the strip table of the peat field mask: 256 rows (one a slot, row 0 zeros) of
    /// normal x, normal z, offset and longest side in metres.
    pub fn get_peat_field_overlay_strip_table_internal(&self) -> PackedFloat32Array {
        PackedFloat32Array::from(self.peat_strip_table().as_slice())
    }

    /// Returns the pixel dimensions used by the coal pit L8 mask payload.
    pub fn get_coal_pit_overlay_size_internal(&self) -> Vector2 {
        self.work_area_overlay_size(WorkAreaMask::CoalPit)
    }

    /// Returns the pixel dimensions used by the agricultural field L8 mask payload.
    pub fn get_agriculture_field_overlay_size_internal(&self) -> Vector2 {
        self.work_area_overlay_size(WorkAreaMask::GrainField)
    }

    /// Returns the pixel dimensions used by the peat field RG8 mask payload.
    pub fn get_peat_field_overlay_size_internal(&self) -> Vector2 {
        self.work_area_overlay_size(WorkAreaMask::PeatField)
    }

    /// Returns `(min_x, min_z, width, height)` for the cropped coal pit mask in world metres.
    pub fn get_coal_pit_overlay_world_bounds_internal(&self) -> Vector4 {
        self.work_area_overlay_world_bounds(WorkAreaMask::CoalPit)
    }

    /// Returns `(min_x, min_z, width, height)` for the cropped field mask in world metres.
    pub fn get_agriculture_field_overlay_world_bounds_internal(&self) -> Vector4 {
        self.work_area_overlay_world_bounds(WorkAreaMask::GrainField)
    }

    /// Returns `(min_x, min_z, width, height)` for the cropped peat field mask in world metres.
    pub fn get_peat_field_overlay_world_bounds_internal(&self) -> Vector4 {
        self.work_area_overlay_world_bounds(WorkAreaMask::PeatField)
    }

    /// Returns the current extractor visual revision for cheap renderer polling. It moves for a
    /// site of any resource, so the coal pit and the peat field masks share it.
    pub fn get_coal_pit_overlay_revision_internal(&self) -> u64 {
        self.resource_extraction.visual_revision()
    }

    fn coverage_pixels(&self, mask: WorkAreaMask) -> Vec<u8> {
        let Some((sites, bounds)) = self.mask_sites_and_bounds(mask) else {
            return Vec::new();
        };
        polygon_overlay_texels(&sites, bounds, mask.edge_feather_m(), |coverage, _| {
            coverage
        })
    }

    fn peat_field_pixels(&self) -> Vec<u8> {
        let mask = WorkAreaMask::PeatField;
        let Some((sites, bounds)) = self.mask_sites_and_bounds(mask) else {
            return Vec::new();
        };
        polygon_overlay_texels(&sites, bounds, mask.edge_feather_m(), |coverage, site| {
            let slot = if coverage == 0 {
                0
            } else {
                peat_field_slot(site)
            };
            [coverage, slot as u8]
        })
        .into_flattened()
    }

    // The rows follow the mask's own sites, so a slot means the same field in both.
    fn peat_strip_table(&self) -> Vec<f32> {
        let mut table = vec![0.0; (PEAT_FIELD_MAX_SLOT + 1) * PEAT_STRIP_ROW_LEN];
        if let Some((sites, _)) = self.mask_sites_and_bounds(WorkAreaMask::PeatField) {
            let rows = table.as_chunks_mut::<PEAT_STRIP_ROW_LEN>().0;
            for (row, site) in rows.iter_mut().skip(1).zip(&sites) {
                *row = peat_strip_row(site.polygon);
            }
        }
        table
    }

    fn work_area_overlay_size(&self, mask: WorkAreaMask) -> Vector2 {
        let Some((_, bounds)) = self.mask_sites_and_bounds(mask) else {
            return Vector2::new(
                POLYGON_EMPTY_OVERLAY_SIZE_PX as f32,
                POLYGON_EMPTY_OVERLAY_SIZE_PX as f32,
            );
        };
        let (target_w, target_h) = polygon_overlay_dimensions(bounds.width(), bounds.height());
        Vector2::new(target_w as f32, target_h as f32)
    }

    fn work_area_overlay_world_bounds(&self, mask: WorkAreaMask) -> Vector4 {
        let Some((_, bounds)) = self.mask_sites_and_bounds(mask) else {
            return Vector4::ZERO;
        };
        Vector4::new(bounds.min_x, bounds.min_y, bounds.width(), bounds.height())
    }

    // The sites `mask` draws, in site order, and the rectangle around them; `None` without any.
    fn mask_sites_and_bounds(
        &self,
        mask: WorkAreaMask,
    ) -> Option<(Vec<PolygonMaskSite<'_>>, PolygonOverlayBounds)> {
        let padding_m = mask.edge_feather_m() + POLYGON_OVERLAY_TARGET_CELL_M;
        let extracted = |kind| {
            let sites = self.resource_extraction.sites().iter();
            sites
                .filter(move |site| DepositKind::from_resource_id(&site.resource_id) == Some(kind))
                .map(|site| site.polygon_world.as_slice())
        };
        match mask {
            WorkAreaMask::CoalPit => {
                self.clipped_mask_sites(extracted(DepositKind::Coal), padding_m)
            }
            WorkAreaMask::PeatField => {
                self.clipped_mask_sites(extracted(DepositKind::Peat), padding_m)
            }
            WorkAreaMask::GrainField => {
                // The ground under a forest area stays a forest's.
                let fields = (self.agriculture.sites().iter())
                    .filter(|site| !is_forest(&site.resource_id));
                self.clipped_mask_sites(fields.map(|site| site.polygon_world.as_slice()), padding_m)
            }
        }
    }

    fn clipped_mask_sites<'a>(
        &self,
        polygons: impl Iterator<Item = &'a [Vector2]>,
        padding_m: f32,
    ) -> Option<(Vec<PolygonMaskSite<'a>>, PolygonOverlayBounds)> {
        let (world_w, world_h) = self.heightmap.world_size();
        if world_w <= 0.0 || world_h <= 0.0 {
            return None;
        }
        let sites: Vec<_> = polygons
            .filter(|polygon| polygon.len() >= 3)
            .filter_map(|polygon| {
                PolygonMaskSite::from_polygon(polygon, padding_m)?
                    .clipped_to_world(world_w * 0.5, world_h * 0.5)
            })
            .collect();
        let bounds = sites
            .iter()
            .map(PolygonMaskSite::bounds)
            .reduce(PolygonOverlayBounds::union)?;
        Some((sites, bounds))
    }
}

// The slot of the peat mask's `site`-th field: 1 upwards, the last one shared by all later fields.
fn peat_field_slot(site: usize) -> usize {
    (site + 1).min(PEAT_FIELD_MAX_SLOT)
}

// A peat field's strip frame: the unit normal of its longest side (the lowest index on a tie)
// into the field, the offset that makes `s = dot(xz, normal) - offset` 0 on that side, and the
// side's length. Zeros for a polygon without a side or an area.
//
// The offset is taken with the rounded normal, so the normal's own rounding (2^-25 a component)
// counts only over the distance to the side, 0.1 mm at 3 km, and not over the 30 km to the map's
// origin. What is left is the rounding of the offset, at most 2 mm (2^-9 m, up to 65 km). A shader
// that computes `s` in f32 adds its own: under 10 mm in all at 30 km, against a 1.5 m ditch.
fn peat_strip_row(polygon: &[Vector2]) -> [f32; PEAT_STRIP_ROW_LEN] {
    let point = |index: usize| {
        let point = polygon[index % polygon.len()];
        [f64::from(point.x), f64::from(point.y)]
    };
    let origin = point(0);
    let mut twice_area = 0.0;
    let mut longest = (0.0, 0);
    for index in 0..polygon.len() {
        let ([ax, az], [bx, bz]) = (point(index), point(index + 1));
        // Relative to the first corner: far from the map's origin the products stay small.
        twice_area += (ax - origin[0]) * (bz - origin[1]) - (bx - origin[0]) * (az - origin[1]);
        let length_sq = (bx - ax).powi(2) + (bz - az).powi(2);
        if length_sq > longest.0 {
            longest = (length_sq, index);
        }
    }
    if longest.0 == 0.0 || twice_area == 0.0 {
        return [0.0; PEAT_STRIP_ROW_LEN];
    }
    let ([ax, az], [bx, bz]) = (point(longest.1), point(longest.1 + 1));
    let length = longest.0.sqrt();
    // The inside is on the (-dz, dx) hand of every side when the signed area is positive.
    let inward = twice_area.signum() / length;
    let normal_x = (-(bz - az) * inward) as f32;
    let normal_z = ((bx - ax) * inward) as f32;
    let offset = ax * f64::from(normal_x) + az * f64::from(normal_z);
    [normal_x, normal_z, offset as f32, length as f32]
}

// The Deposits view's RGBA8 texels: alpha is the richness shown, red, green and blue are the
// coal's part of it, so a coal texel holds one value four times and red 0 means peat. Where both
// kinds lie the richer one shows, coal on a tie. O(texels), one grid read a painted kind.
fn deposit_overlay_pixels(
    deposits: &ResourceDepositSystem,
    target_w: usize,
    target_h: usize,
) -> Vec<u8> {
    let (resource_w, resource_h) = deposits.grid_dimensions();
    if target_w == 0 || target_h == 0 || resource_w == 0 || resource_h == 0 {
        return Vec::new();
    }
    let [has_coal, has_peat] = DepositKind::ALL.map(|kind| deposits.has_deposits(kind));
    let richness = |painted: bool, kind, x, z| {
        if painted {
            deposits.richness_at(kind, x, z)
        } else {
            0
        }
    };

    let mut pixels = Vec::with_capacity(target_w * target_h * 4);
    for z in 0..target_h {
        let sample_z = scaled_index(z, target_h, resource_h);
        for x in 0..target_w {
            let sample_x = scaled_index(x, target_w, resource_w);
            let coal = richness(has_coal, DepositKind::Coal, sample_x, sample_z);
            let peat = richness(has_peat, DepositKind::Peat, sample_x, sample_z);
            let shown = coal.max(peat);
            if shown == 0 {
                pixels.extend_from_slice(&[0, 0, 0, 0]);
                continue;
            }
            let normalized = (f32::from(shown) / f32::from(RESOURCE_RICHNESS_MAX)).clamp(0.0, 1.0);
            let channel = (normalized * 255.0).round() as u8;
            let coal_part = if coal == shown { channel } else { 0 };
            pixels.extend_from_slice(&[coal_part, coal_part, coal_part, channel]);
        }
    }
    pixels
}

// The mask's texels, row by row: `texel` gets the coverage byte and the index of the site it comes
// from, the one with the largest coverage and the first of them on a tie (0 where none covers).
// O(texels x edges of the sites in the texel's bucket), rows in parallel.
fn polygon_overlay_texels<T: Send>(
    mask_sites: &[PolygonMaskSite<'_>],
    bounds: PolygonOverlayBounds,
    feather_m: f32,
    texel: impl Fn(u8, usize) -> T + Sync,
) -> Vec<T> {
    let (target_w, target_h) = polygon_overlay_dimensions(bounds.width(), bounds.height());
    if target_w == 0 || target_h == 0 {
        return Vec::new();
    }
    let texel_w_m = overlay_texel_step_m(target_w, bounds.width());
    let texel_h_m = overlay_texel_step_m(target_h, bounds.height());
    let site_grid = PolygonMaskGrid::build(mask_sites, bounds);

    // Godot's main thread builds overlay images: shared pool (CODE-17).
    crate::thread_pools::install(|| {
        (0..target_h)
            .into_par_iter()
            .flat_map_iter(|z| {
                let sites = mask_sites;
                let site_grid = &site_grid;
                let texel = &texel;
                let world_z = pixel_world_coord_in_bounds(z, target_h, bounds.min_y, bounds.max_y);
                (0..target_w).map(move |x| {
                    let world_pos = Vector2::new(
                        pixel_world_coord_in_bounds(x, target_w, bounds.min_x, bounds.max_x),
                        world_z,
                    );
                    let mut alpha = 0.0_f32;
                    let mut covering_site = 0;
                    // Buckets list their sites in ascending order, so the first keeps a tie.
                    for &site_idx in site_grid.site_indices_for(world_pos) {
                        let site = &sites[site_idx];
                        if !site.contains(world_pos) {
                            continue;
                        }
                        let site_alpha = pixel_soft_mask_alpha(
                            world_pos,
                            texel_w_m,
                            texel_h_m,
                            site.polygon,
                            feather_m,
                        );
                        if site_alpha > alpha {
                            alpha = site_alpha;
                            covering_site = site_idx;
                        }
                        if alpha >= 1.0 {
                            break;
                        }
                    }
                    texel((alpha * 255.0).round() as u8, covering_site)
                })
            })
            .collect()
    })
}

struct PolygonMaskGrid {
    bounds: PolygonOverlayBounds,
    width: usize,
    height: usize,
    cell_w_m: f32,
    cell_h_m: f32,
    cells: Vec<Vec<usize>>,
}

impl PolygonMaskGrid {
    fn build(sites: &[PolygonMaskSite<'_>], bounds: PolygonOverlayBounds) -> Self {
        let width = polygon_mask_grid_axis_len(bounds.width());
        let height = polygon_mask_grid_axis_len(bounds.height());
        let cell_w_m = bounds.width().max(f32::EPSILON) / width as f32;
        let cell_h_m = bounds.height().max(f32::EPSILON) / height as f32;
        let mut cells = vec![Vec::new(); width * height];

        for (site_idx, site) in sites.iter().enumerate() {
            let min_x = Self::axis_index(site.min_x, bounds.min_x, cell_w_m, width);
            let max_x = Self::axis_index(site.max_x, bounds.min_x, cell_w_m, width);
            let min_y = Self::axis_index(site.min_y, bounds.min_y, cell_h_m, height);
            let max_y = Self::axis_index(site.max_y, bounds.min_y, cell_h_m, height);
            for y in min_y..=max_y {
                let row = y * width;
                for x in min_x..=max_x {
                    cells[row + x].push(site_idx);
                }
            }
        }

        Self {
            bounds,
            width,
            height,
            cell_w_m,
            cell_h_m,
            cells,
        }
    }

    fn site_indices_for(&self, point: Vector2) -> &[usize] {
        let x = Self::axis_index(point.x, self.bounds.min_x, self.cell_w_m, self.width);
        let y = Self::axis_index(point.y, self.bounds.min_y, self.cell_h_m, self.height);
        &self.cells[y * self.width + x]
    }

    fn axis_index(value: f32, min: f32, cell_size: f32, count: usize) -> usize {
        if count <= 1
            || !value.is_finite()
            || !min.is_finite()
            || !cell_size.is_finite()
            || cell_size <= 0.0
        {
            return 0;
        }
        let raw = ((value - min) / cell_size).floor();
        if raw <= 0.0 {
            0
        } else if raw >= count as f32 {
            count - 1
        } else {
            raw as usize
        }
    }
}

#[derive(Clone, Copy)]
struct PolygonMaskSite<'a> {
    polygon: &'a [Vector2],
    min_x: f32,
    max_x: f32,
    min_y: f32,
    max_y: f32,
}

impl<'a> PolygonMaskSite<'a> {
    fn from_polygon(polygon: &'a [Vector2], padding_m: f32) -> Option<Self> {
        let mut points = polygon.iter();
        let first = *points.next()?;
        let mut min_x = first.x;
        let mut max_x = first.x;
        let mut min_y = first.y;
        let mut max_y = first.y;
        for point in points {
            min_x = min_x.min(point.x);
            max_x = max_x.max(point.x);
            min_y = min_y.min(point.y);
            max_y = max_y.max(point.y);
        }
        Some(Self {
            polygon,
            min_x: min_x - padding_m,
            max_x: max_x + padding_m,
            min_y: min_y - padding_m,
            max_y: max_y + padding_m,
        })
    }

    fn clipped_to_world(mut self, half_w: f32, half_h: f32) -> Option<Self> {
        self.min_x = self.min_x.clamp(-half_w, half_w);
        self.max_x = self.max_x.clamp(-half_w, half_w);
        self.min_y = self.min_y.clamp(-half_h, half_h);
        self.max_y = self.max_y.clamp(-half_h, half_h);
        if self.max_x <= self.min_x || self.max_y <= self.min_y {
            return None;
        }
        Some(self)
    }

    fn bounds(&self) -> PolygonOverlayBounds {
        PolygonOverlayBounds {
            min_x: self.min_x,
            max_x: self.max_x,
            min_y: self.min_y,
            max_y: self.max_y,
        }
    }

    fn contains(&self, point: Vector2) -> bool {
        point.x >= self.min_x
            && point.x <= self.max_x
            && point.y >= self.min_y
            && point.y <= self.max_y
    }
}

#[derive(Clone, Copy)]
struct PolygonOverlayBounds {
    min_x: f32,
    max_x: f32,
    min_y: f32,
    max_y: f32,
}

impl PolygonOverlayBounds {
    fn union(self, other: Self) -> Self {
        Self {
            min_x: self.min_x.min(other.min_x),
            max_x: self.max_x.max(other.max_x),
            min_y: self.min_y.min(other.min_y),
            max_y: self.max_y.max(other.max_y),
        }
    }

    fn width(self) -> f32 {
        (self.max_x - self.min_x).max(0.0)
    }

    fn height(self) -> f32 {
        (self.max_y - self.min_y).max(0.0)
    }
}

fn polygon_overlay_dimensions(world_w: f32, world_h: f32) -> (usize, usize) {
    (
        polygon_overlay_axis_len(world_w),
        polygon_overlay_axis_len(world_h),
    )
}

fn polygon_overlay_axis_len(world_size_m: f32) -> usize {
    if !world_size_m.is_finite() || world_size_m <= 0.0 {
        return 0;
    }
    ((world_size_m / POLYGON_OVERLAY_TARGET_CELL_M).ceil() as usize + 1)
        .clamp(POLYGON_OVERLAY_MIN_SIZE_PX, POLYGON_OVERLAY_MAX_SIZE_PX)
}

fn polygon_mask_grid_axis_len(world_size_m: f32) -> usize {
    if !world_size_m.is_finite() || world_size_m <= 0.0 {
        return 1;
    }
    ((world_size_m / POLYGON_MASK_BUCKET_TARGET_CELL_M).ceil() as usize)
        .clamp(1, POLYGON_MASK_BUCKET_MAX_AXIS)
}

fn overlay_texel_step_m(target_len: usize, world_size_m: f32) -> f32 {
    if target_len <= 1 {
        return world_size_m.max(0.0);
    }
    world_size_m / target_len.saturating_sub(1) as f32
}

fn pixel_world_coord_in_bounds(index: usize, target_len: usize, min: f32, max: f32) -> f32 {
    min + overlay_texel_step_m(target_len, max - min) * index as f32
}

fn pixel_soft_mask_alpha(
    point: Vector2,
    texel_w_m: f32,
    texel_h_m: f32,
    polygon: &[Vector2],
    feather_m: f32,
) -> f32 {
    let mut total = 0.0;
    let mut samples = 0;
    for sample_y in 0..POLYGON_MASK_SUPERSAMPLE_AXIS {
        let offset_y =
            supersample_offset(sample_y, POLYGON_MASK_SUPERSAMPLE_AXIS) * texel_h_m.max(0.0);
        for sample_x in 0..POLYGON_MASK_SUPERSAMPLE_AXIS {
            let offset_x =
                supersample_offset(sample_x, POLYGON_MASK_SUPERSAMPLE_AXIS) * texel_w_m.max(0.0);
            total += polygon_soft_mask_alpha(
                Vector2::new(point.x + offset_x, point.y + offset_y),
                polygon,
                feather_m,
            );
            samples += 1;
        }
    }
    total / samples as f32
}

fn supersample_offset(sample: usize, sample_count: usize) -> f32 {
    (sample as f32 + 0.5) / sample_count.max(1) as f32 - 0.5
}

fn polygon_soft_mask_alpha(point: Vector2, polygon: &[Vector2], feather_m: f32) -> f32 {
    if !point_in_polygon(point, polygon) {
        return 0.0;
    }
    smoothstep(
        0.0,
        feather_m.max(f32::EPSILON),
        point_distance_to_polygon_edges(point, polygon),
    )
}

fn point_distance_to_polygon_edges(point: Vector2, polygon: &[Vector2]) -> f32 {
    if polygon.is_empty() {
        return 0.0;
    }

    let mut min_distance = f32::INFINITY;
    let mut prev = polygon[polygon.len() - 1];
    for &curr in polygon {
        min_distance = min_distance.min(point_segment_distance(point, prev, curr));
        prev = curr;
    }
    min_distance
}

fn point_segment_distance(point: Vector2, a: Vector2, b: Vector2) -> f32 {
    let ab_x = b.x - a.x;
    let ab_y = b.y - a.y;
    let ap_x = point.x - a.x;
    let ap_y = point.y - a.y;
    let len_sq = ab_x * ab_x + ab_y * ab_y;
    if len_sq <= f32::EPSILON {
        let dx = point.x - a.x;
        let dy = point.y - a.y;
        return (dx * dx + dy * dy).sqrt();
    }

    let t = ((ap_x * ab_x + ap_y * ab_y) / len_sq).clamp(0.0, 1.0);
    let closest_x = a.x + ab_x * t;
    let closest_y = a.y + ab_y * t;
    let dx = point.x - closest_x;
    let dy = point.y - closest_y;
    (dx * dx + dy * dy).sqrt()
}

fn smoothstep(edge0: f32, edge1: f32, value: f32) -> f32 {
    let t = ((value - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn scaled_index(index: usize, target_len: usize, source_len: usize) -> usize {
    if target_len <= 1 || source_len <= 1 {
        return 0;
    }
    (index.saturating_mul(source_len) / target_len).min(source_len - 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::agriculture::{AgricultureSystem, FieldSite};
    use crate::simulation::core::config::WorldConfig;
    use crate::simulation::extraction::{ExtractorSite, ResourceExtractionSystem};
    use crate::simulation::parcels::hash::fnv1a;

    fn polygon(points: &[(f32, f32)]) -> Vec<Vector2> {
        points.iter().map(|&(x, z)| Vector2::new(x, z)).collect()
    }

    fn core_with_sites(extractors: &[(&str, &[(f32, f32)])], fields: &[&[(f32, f32)]]) -> SimCore {
        let mut core = SimCore::new(WorldConfig::new(2_048.0, 2_048.0, 40.0, 10.0));
        let sites = extractors.iter().enumerate();
        core.resource_extraction = ResourceExtractionSystem::from_sites(
            sites
                .map(|(building_idx, &(resource_id, points))| ExtractorSite {
                    building_idx,
                    resource_id: resource_id.to_owned(),
                    polygon_world: polygon(points),
                    area_m2: 1.0,
                    total_reserve_units: 1.0,
                    reserve_density_kg_per_m2: 1.0,
                    extracted_units: 0.0,
                })
                .collect(),
        );
        let sites = fields.iter().enumerate();
        core.agriculture = AgricultureSystem::from_sites(
            sites
                .map(|(building_idx, &points)| FieldSite {
                    building_idx,
                    resource_id: "grain".to_owned(),
                    polygon_world: polygon(points),
                    area_m2: 1.0,
                    productive_m2: 1.0,
                    opened_day: 0,
                })
                .collect(),
        );
        core
    }

    // Recorded before the site collectors were shared (`ECON-51` round PT-4a) and the peat fields
    // left the pit mask (round PT-4b): a peat field between the pits moves no byte.
    #[test]
    fn coal_pit_and_grain_field_masks_keep_their_recorded_bytes() {
        let west = [
            (-310.0, -95.0),
            (-120.5, -140.0),
            (-60.0, 33.0),
            (-201.0, 87.5),
        ];
        let east = [
            (-62.0, 20.0),
            (140.0, 12.5),
            (151.0, 160.0),
            (30.0, 111.0),
            (-55.0, 170.0),
        ];
        let peat = [(-90.0, -600.0), (400.0, -600.0), (400.0, 40.0)];
        let extractors: [(&str, &[_]); 3] = [("coal", &west), ("peat", &peat), ("coal", &east)];
        let core = core_with_sites(&extractors, &[&east, &west]);
        let row = |mask| {
            let (_, bounds) = core.mask_sites_and_bounds(mask).unwrap();
            let bytes = core.coverage_pixels(mask);
            let rect = [bounds.min_x, bounds.min_y, bounds.width(), bounds.height()];
            (rect, bytes.len(), fnv1a(&bytes))
        };
        assert_eq!(
            [row(WorkAreaMask::CoalPit), row(WorkAreaMask::GrainField)],
            [
                (
                    [-317.0, -147.0, 475.0, 324.0],
                    38_957,
                    15_146_976_381_296_137_382
                ),
                (
                    [-314.0, -144.0, 469.0, 318.0],
                    37_760,
                    8_979_107_971_424_941_719
                )
            ]
        );
    }

    const IRREGULAR_FIELD: [(f32, f32); 7] = [
        (0.0, 0.0),
        (310.0, -45.0),
        (520.0, 60.0),
        (480.0, 390.0),
        (250.0, 340.0),
        (-90.0, 700.0),  // the longest side runs from here ...
        (-160.0, 150.0), // ... to here
    ];

    #[test]
    fn peat_strips_start_at_the_longest_side_and_grow_into_the_field() {
        // Near the origin, then at 30 km: `s` as a shader takes it, wholly in f32.
        for (shift, tolerance_m) in [(0.0, 0.001), (29_500.0, 0.01)] {
            let mut field = polygon(&IRREGULAR_FIELD);
            for point in &mut field {
                *point += Vector2::new(shift, -shift);
            }
            let (from, to) = (field[5], field[6]);
            let sum = field.iter().fold(Vector2::ZERO, |sum, point| sum + *point);
            let inside = sum / field.len() as f32;
            assert!(point_in_polygon(inside, &field));
            let row = peat_strip_row(&field);
            let [normal_x, normal_z, offset, length] = row;
            field.reverse();
            let reversed = peat_strip_row(&field);
            assert_eq!(reversed[..2], row[..2], "either winding points inward");
            assert!((reversed[2] - offset).abs() < tolerance_m);
            assert_eq!(reversed[3], length);

            assert!((normal_x.hypot(normal_z) - 1.0).abs() < 1.0e-6);
            assert!(normal_x > 0.99, "the field lies east of its longest side");
            assert!((length - 70.0_f32.hypot(550.0)).abs() < 0.01);
            let s = |point: Vector2| point.x * normal_x + point.y * normal_z - offset;
            assert!(s(from).abs() < tolerance_m, "{}", s(from));
            assert!(s(to).abs() < tolerance_m, "{}", s(to));
            assert!(s(inside) > 100.0);
        }
    }

    #[test]
    fn peat_strips_take_the_first_of_equal_sides_and_no_degenerate_field() {
        let square = polygon(&[(10.0, 5.0), (30.0, 5.0), (30.0, 25.0), (10.0, 25.0)]);
        assert_eq!(peat_strip_row(&square), [0.0, 1.0, 5.0, 20.0]);
        for flat in [[(4.0, 4.0); 3], [(0.0, 0.0), (10.0, 10.0), (30.0, 30.0)]] {
            assert_eq!(peat_strip_row(&polygon(&flat)), [0.0; 4]);
        }
    }

    #[test]
    fn peat_mask_names_the_field_of_every_covered_texel() {
        // Two fields over one another by a 20 m band, mirrored about x = 0; a coal pit beside.
        let west = [(-100.0, -40.0), (10.0, -40.0), (10.0, 40.0), (-100.0, 40.0)];
        let east = [(-10.0, -40.0), (100.0, -40.0), (100.0, 40.0), (-10.0, 40.0)];
        let coal = [(300.0, 0.0), (400.0, 0.0), (400.0, 100.0)];
        let core = core_with_sites(&[("peat", &west), ("coal", &coal), ("peat", &east)], &[]);
        let (sites, bounds) = core.mask_sites_and_bounds(WorkAreaMask::PeatField).unwrap();
        assert_eq!(sites.len(), 2);
        let (width, height) = polygon_overlay_dimensions(bounds.width(), bounds.height());
        let pixels = core.peat_field_pixels();
        let texels = pixels.as_chunks::<2>().0;
        assert_eq!(texels.len(), width * height);
        let step = overlay_texel_step_m(width, bounds.width());
        let texel_at = |x: f32| {
            let column = ((x - bounds.min_x) / step).round() as usize;
            texels[height / 2 * width + column]
        };
        assert_eq!(texel_at(-50.0), [255, 1]);
        assert_eq!(texel_at(50.0), [255, 2]);
        assert_eq!(
            texel_at(0.0),
            [255, 1],
            "both cover it fully: the lower slot"
        );
        // The west field fades out towards x = 10 while the east one is full there.
        assert_eq!(texel_at(8.0), [255, 2]);
        assert_eq!(texel_at(-102.0), [0, 0]);
        assert!(
            texels
                .iter()
                .all(|&[coverage, slot]| (coverage == 0) == (slot == 0))
        );

        let table = core.peat_strip_table();
        assert_eq!(table.len(), 256 * 4);
        assert_eq!(table[..4], [0.0; 4]);
        assert_eq!(table[4..8], [0.0, 1.0, -40.0, 110.0]);
        assert_eq!(table[8..12], [0.0, 1.0, -40.0, 110.0]);
        assert!(table[12..].iter().all(|&value| value == 0.0));
        assert_eq!([0, 254, 255, 900].map(peat_field_slot), [1, 255, 255, 255]);
    }

    #[test]
    fn a_city_with_only_coal_has_no_peat_mask() {
        let coal = [(0.0, 0.0), (100.0, 0.0), (100.0, 100.0)];
        let core = core_with_sites(&[("coal", &coal)], &[&coal]);
        assert!(core.peat_field_pixels().is_empty());
        assert_eq!(
            core.get_peat_field_overlay_size_internal(),
            Vector2::new(2.0, 2.0)
        );
        assert_eq!(
            core.get_peat_field_overlay_world_bounds_internal(),
            Vector4::ZERO
        );
        assert!(core.peat_strip_table().iter().all(|&value| value == 0.0));
    }

    #[test]
    #[ignore = "unprofiled production-area geometry; run alone with --release --ignored --nocapture"]
    fn benchmark_work_area_polygon_queries() {
        use std::hint::black_box;
        use std::time::Instant;
        let queries: Vec<_> = (0..4_096)
            .map(|index| {
                Vector2::new(
                    (index % 64) as f32 * 2.0 - 64.0,
                    (index / 64) as f32 * 2.0 - 64.0,
                )
            })
            .collect();
        for vertices in [4, 16, 64] {
            let polygon: Vec<_> = (0..vertices)
                .map(|index| {
                    let angle = index as f32 * std::f32::consts::TAU / vertices as f32;
                    Vector2::new(angle.cos() * 40.0, angle.sin() * 40.0)
                })
                .collect();
            let mut samples = Vec::with_capacity(21);
            for sample in 0..24 {
                let start = Instant::now();
                for _ in 0..64 {
                    for &point in &queries {
                        black_box(polygon_soft_mask_alpha(
                            black_box(point),
                            black_box(&polygon),
                            2.0,
                        ));
                    }
                }
                if sample >= 3 {
                    samples.push(start.elapsed().as_secs_f64() * 1_000.0);
                }
            }
            let checksum = queries
                .iter()
                .enumerate()
                .fold(0u64, |sum, (index, point)| {
                    sum.wrapping_add((index as u64 + 1).wrapping_mul(u64::from(
                        polygon_soft_mask_alpha(*point, &polygon, 2.0).to_bits(),
                    )))
                });
            samples.sort_by(f64::total_cmp);
            println!(
                "work_area_geometry vertices={vertices} queries=262144 median_ms={:.6} checksum={checksum}",
                samples[samples.len() / 2]
            );
        }
    }

    #[test]
    fn deposit_overlay_tells_coal_from_peat() {
        let mut deposits = ResourceDepositSystem::with_chunking(5, 1, 10.0, 4);
        for (x, coal, peat) in [(1, 700, 0), (2, 0, 700), (3, 400, 1000), (4, 1000, 1000)] {
            deposits.set_richness_at(DepositKind::Coal, x, 0, coal);
            deposits.set_richness_at(DepositKind::Peat, x, 0, peat);
        }
        assert_eq!(
            deposit_overlay_pixels(&deposits, 5, 1).as_chunks::<4>().0,
            [
                [0; 4],
                [179; 4],       // coal alone
                [0, 0, 0, 179], // peat alone
                [0, 0, 0, 255], // the richer kind shows
                [255; 4],       // coal on a tie
            ]
        );
    }

    #[test]
    fn coal_pit_soft_mask_does_not_bleed_outside_polygon() {
        let polygon = [
            Vector2::new(-10.0, -10.0),
            Vector2::new(10.0, -10.0),
            Vector2::new(10.0, 10.0),
            Vector2::new(-10.0, 10.0),
        ];

        assert_eq!(
            polygon_soft_mask_alpha(Vector2::new(10.5, 0.0), &polygon, 4.0),
            0.0
        );
        assert_eq!(
            polygon_soft_mask_alpha(Vector2::new(11.0, 11.0), &polygon, 4.0),
            0.0
        );
        assert!(
            polygon_soft_mask_alpha(Vector2::new(8.0, 0.0), &polygon, 4.0) > 0.0,
            "inside edge feather should still soften the boundary"
        );
        assert_eq!(
            polygon_soft_mask_alpha(Vector2::new(0.0, 0.0), &polygon, 4.0),
            1.0
        );
    }

    #[test]
    fn polygon_mask_grid_limits_candidates_to_overlapping_cell() {
        let near_polygon = [
            Vector2::new(0.0, 0.0),
            Vector2::new(10.0, 0.0),
            Vector2::new(10.0, 10.0),
            Vector2::new(0.0, 10.0),
        ];
        let far_polygon = [
            Vector2::new(1000.0, 0.0),
            Vector2::new(1010.0, 0.0),
            Vector2::new(1010.0, 10.0),
            Vector2::new(1000.0, 10.0),
        ];
        let sites = [
            PolygonMaskSite::from_polygon(&near_polygon, 0.0).expect("near mask site"),
            PolygonMaskSite::from_polygon(&far_polygon, 0.0).expect("far mask site"),
        ];
        let bounds = sites[0].bounds().union(sites[1].bounds());
        let grid = PolygonMaskGrid::build(&sites, bounds);

        let candidates = grid.site_indices_for(Vector2::new(5.0, 5.0));
        assert!(candidates.contains(&0));
        assert!(!candidates.contains(&1));
    }
}
