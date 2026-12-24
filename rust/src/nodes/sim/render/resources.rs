// SPDX-License-Identifier: GPL-3.0-or-later

//! Authored resource overlay rendering bridge.

use crate::nodes::sim::core::SimCore;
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
const POLYGON_MASK_SUPERSAMPLE_AXIS: usize = 2;
const POLYGON_MASK_BUCKET_TARGET_CELL_M: f32 = 64.0;
const POLYGON_MASK_BUCKET_MAX_AXIS: usize = 512;

impl SimCore {
    /// Returns the authored richness of every deposit kind as terrain-sized RGBA8 overlay data.
    pub fn get_world_deposit_overlay_data_internal(&self) -> PackedByteArray {
        PackedByteArray::from_iter(deposit_overlay_pixels(
            &self.resource_deposits,
            self.heightmap.width,
            self.heightmap.height,
        ))
    }

    /// Returns committed extraction polygons as a high-resolution L8 pit mask: coal pits, and
    /// peat fields until they have their own look (`ECON-51` round PT-4).
    pub fn get_coal_pit_overlay_data_internal(&self) -> PackedByteArray {
        let Some((mask_sites, bounds)) = self.coal_pit_mask_sites_and_bounds() else {
            return PackedByteArray::new();
        };
        PackedByteArray::from_iter(polygon_overlay_pixels(
            &mask_sites,
            bounds,
            COAL_PIT_EDGE_FEATHER_M,
        ))
    }

    /// Returns committed agricultural field polygons as a high-resolution L8 mask.
    pub fn get_agriculture_field_overlay_data_internal(&self) -> PackedByteArray {
        let Some((mask_sites, bounds)) = self.field_mask_sites_and_bounds() else {
            return PackedByteArray::new();
        };
        PackedByteArray::from_iter(polygon_overlay_pixels(
            &mask_sites,
            bounds,
            FIELD_OVERLAY_EDGE_FEATHER_M,
        ))
    }

    /// Returns the pixel dimensions used by the coal pit L8 mask payload.
    pub fn get_coal_pit_overlay_size_internal(&self) -> Vector2 {
        let Some((_, bounds)) = self.coal_pit_mask_sites_and_bounds() else {
            return Vector2::new(
                POLYGON_EMPTY_OVERLAY_SIZE_PX as f32,
                POLYGON_EMPTY_OVERLAY_SIZE_PX as f32,
            );
        };
        let (target_w, target_h) = polygon_overlay_dimensions(bounds.width(), bounds.height());
        Vector2::new(target_w as f32, target_h as f32)
    }

    /// Returns the pixel dimensions used by the agricultural field L8 mask payload.
    pub fn get_agriculture_field_overlay_size_internal(&self) -> Vector2 {
        let Some((_, bounds)) = self.field_mask_sites_and_bounds() else {
            return Vector2::new(
                POLYGON_EMPTY_OVERLAY_SIZE_PX as f32,
                POLYGON_EMPTY_OVERLAY_SIZE_PX as f32,
            );
        };
        let (target_w, target_h) = polygon_overlay_dimensions(bounds.width(), bounds.height());
        Vector2::new(target_w as f32, target_h as f32)
    }

    /// Returns `(min_x, min_z, width, height)` for the cropped coal pit mask in world metres.
    pub fn get_coal_pit_overlay_world_bounds_internal(&self) -> Vector4 {
        let Some((_, bounds)) = self.coal_pit_mask_sites_and_bounds() else {
            return Vector4::ZERO;
        };
        Vector4::new(bounds.min_x, bounds.min_y, bounds.width(), bounds.height())
    }

    /// Returns `(min_x, min_z, width, height)` for the cropped field mask in world metres.
    pub fn get_agriculture_field_overlay_world_bounds_internal(&self) -> Vector4 {
        let Some((_, bounds)) = self.field_mask_sites_and_bounds() else {
            return Vector4::ZERO;
        };
        Vector4::new(bounds.min_x, bounds.min_y, bounds.width(), bounds.height())
    }

    /// Returns the current extractor visual revision for cheap renderer polling.
    pub fn get_coal_pit_overlay_revision_internal(&self) -> u64 {
        self.resource_extraction.visual_revision()
    }

    fn coal_pit_mask_sites_and_bounds(
        &self,
    ) -> Option<(Vec<PolygonMaskSite<'_>>, PolygonOverlayBounds)> {
        let (world_w, world_h) = self.heightmap.world_size();
        if world_w <= 0.0 || world_h <= 0.0 {
            return None;
        }
        let half_w = world_w * 0.5;
        let half_h = world_h * 0.5;
        let bounds_padding_m = COAL_PIT_EDGE_FEATHER_M + POLYGON_OVERLAY_TARGET_CELL_M;
        let mut mask_sites = Vec::new();
        let mut bounds: Option<PolygonOverlayBounds> = None;
        for site in self.resource_extraction.sites() {
            if DepositKind::from_resource_id(&site.resource_id).is_none()
                || site.polygon_world.len() < 3
            {
                continue;
            }
            let Some(mask_site) =
                PolygonMaskSite::from_polygon(&site.polygon_world, bounds_padding_m)
                    .and_then(|site| site.clipped_to_world(half_w, half_h))
            else {
                continue;
            };
            bounds = Some(match bounds {
                Some(existing) => existing.union(mask_site.bounds()),
                None => mask_site.bounds(),
            });
            mask_sites.push(mask_site);
        }
        Some((mask_sites, bounds?))
    }

    fn field_mask_sites_and_bounds(
        &self,
    ) -> Option<(Vec<PolygonMaskSite<'_>>, PolygonOverlayBounds)> {
        let (world_w, world_h) = self.heightmap.world_size();
        if world_w <= 0.0 || world_h <= 0.0 {
            return None;
        }
        let half_w = world_w * 0.5;
        let half_h = world_h * 0.5;
        let bounds_padding_m = FIELD_OVERLAY_EDGE_FEATHER_M + POLYGON_OVERLAY_TARGET_CELL_M;
        let mut mask_sites = Vec::new();
        let mut bounds: Option<PolygonOverlayBounds> = None;
        for site in self.agriculture.sites() {
            if site.polygon_world.len() < 3 {
                continue;
            }
            let Some(mask_site) =
                PolygonMaskSite::from_polygon(&site.polygon_world, bounds_padding_m)
                    .and_then(|site| site.clipped_to_world(half_w, half_h))
            else {
                continue;
            };
            bounds = Some(match bounds {
                Some(existing) => existing.union(mask_site.bounds()),
                None => mask_site.bounds(),
            });
            mask_sites.push(mask_site);
        }
        Some((mask_sites, bounds?))
    }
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

fn polygon_overlay_pixels(
    mask_sites: &[PolygonMaskSite<'_>],
    bounds: PolygonOverlayBounds,
    feather_m: f32,
) -> Vec<u8> {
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
                let world_z = pixel_world_coord_in_bounds(z, target_h, bounds.min_y, bounds.max_y);
                (0..target_w).map(move |x| {
                    let world_pos = Vector2::new(
                        pixel_world_coord_in_bounds(x, target_w, bounds.min_x, bounds.max_x),
                        world_z,
                    );
                    let mut alpha = 0.0_f32;
                    for &site_idx in site_grid.site_indices_for(world_pos) {
                        let site = &sites[site_idx];
                        if !site.contains(world_pos) {
                            continue;
                        }
                        alpha = alpha.max(pixel_soft_mask_alpha(
                            world_pos,
                            texel_w_m,
                            texel_h_m,
                            site.polygon,
                            feather_m,
                        ));
                        if alpha >= 1.0 {
                            break;
                        }
                    }
                    (alpha * 255.0).round() as u8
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
                })
                .collect(),
        );
        core
    }

    // Recorded before the site collectors were shared (`ECON-51` round PT-4a).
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
        let core = core_with_sites(&[("coal", &west), ("peat", &east)], &[&east, &west]);
        let row = |(sites, bounds): (Vec<_>, PolygonOverlayBounds), feather_m| {
            let bytes = polygon_overlay_pixels(&sites, bounds, feather_m);
            let rect = [bounds.min_x, bounds.min_y, bounds.width(), bounds.height()];
            (rect, bytes.len(), fnv1a(&bytes))
        };
        let pit = core.coal_pit_mask_sites_and_bounds().unwrap();
        let grain = core.field_mask_sites_and_bounds().unwrap();
        assert_eq!(
            [
                row(pit, COAL_PIT_EDGE_FEATHER_M),
                row(grain, FIELD_OVERLAY_EDGE_FEATHER_M),
            ],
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
