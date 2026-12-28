// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixed-resolution crown coverage from the renderer's accepted canopy decisions.

use super::*;
use crate::nodes::sim::render::vegetation_product::canopy_cover_scale;
use crate::simulation::biome::{Biome, BiomeMap};
use std::sync::atomic::{AtomicU64, Ordering};

// Independent of the saved candidate spacing. One world-aligned 1 m sample per bit produces
// the area fraction of a crown-disc union in an 8 m texel; bilinear filtering joins texels.
/// Edge of one coverage texel in metres.
pub(super) const TEXEL_M: f32 = 8.0;
const SAMPLES: usize = 8;
// Nominal crown discs smooth over mesh and width jitter but shrink with the draw height cap.
const CROWN_RADII_M: [f32; 2] = [3.0, 3.5];
const MAX_CROWN_M: f32 = 3.5 * 1.35;

/// The texel grid of a square of `span` metres at `origin`, in texels of [`TEXEL_M`]: its first
/// texel and the texel past its last, one texel beyond the square on every side. The land cover
/// and the biome texture (`VEG-53`) of a patch share it.
pub(super) fn texel_span(origin: Vector2, span: f32) -> (Vector2, Vector2) {
    let first = (origin / TEXEL_M).floor() - Vector2::ONE;
    let end = ((origin + Vector2::splat(span)) / TEXEL_M).ceil() + Vector2::ONE;
    (first, end)
}

/// Visible crown radius for terrain coverage and the bulldoze preview marker.
pub(super) fn crown_radius(plant: &Plant) -> f32 {
    CROWN_RADII_M
        .get(usize::from(plant.species))
        .map_or(plant.scale, |radius| radius * canopy_cover_scale(plant))
}

/// Bytes a texel of the floor field ([`Coverage::floor_bytes`]): an RGBA8 texture, uploaded as it
/// is stored; A is the exposed bedrock at the texel's centre (`VEG-48`).
pub(super) const FLOOR_CHANNELS: usize = 4;

/// Texels a terrain patch's land cover is built past its published one-texel border: the floor
/// channels' stand mean reaches [`super::STAND_RADIUS_TEXELS`] texels around each published
/// texel, and must find real crowns there rather than the clamped grid edge.
pub(super) const FLOOR_BORDER_TEXELS: usize = 1 + super::STAND_RADIUS_TEXELS;

/// The biome classes the forest floor grows without the stand ramp: dry heath, lakeshore, esker
/// and water (a water texel's dry rim is shore): the classes whose floor set (`understory_set` in
/// `understory_share.gdshaderinc`, `BIOME_SETS` in `understory_floor.gd`) is dry heath or
/// lakeshore. Rocky forest grows the mesic floor under its stand; its rock is the exposed bedrock
/// (`VEG-48`).
const OPEN_CANOPY_CLASSES: [Biome; 4] = [
    Biome::DryHeathForest,
    Biome::Lakeshore,
    Biome::Esker,
    Biome::Water,
];

/// A single patch allocation shared by the parallel candidate walk.
pub(super) struct Coverage {
    origin: Vector2,
    width: usize,
    height: usize,
    // Texels built beyond the published one-texel border on every side (0 for most readers).
    extra: usize,
    samples: Vec<AtomicU64>,
}

impl Coverage {
    /// Evaluates O(K + A) local candidates/additions with indexed footprint queries.
    /// Each accepted crown touches at most nine texels and 64 fixed samples per texel.
    pub(super) fn build(core: &impl VegetationWorld, origin: Vector2, span: f32) -> Self {
        Self::build_bordered(core, origin, span, 1)
    }

    /// [`Self::build`] with `border` texels past the square on every side (at least one); the
    /// published grid ([`Self::floor_bytes`], [`Self::coarse_means`]) keeps one.
    pub(super) fn build_bordered(
        core: &impl VegetationWorld,
        origin: Vector2,
        span: f32,
        border: usize,
    ) -> Self {
        let extra = border.max(1) - 1;
        let (first, end) = texel_span(origin, span);
        let (first, end) = (
            first - Vector2::splat(extra as f32),
            end + Vector2::splat(extra as f32),
        );
        let width = (end.x - first.x) as usize;
        let height = (end.y - first.y) as usize;
        let coverage = Self {
            origin: first * TEXEL_M,
            width,
            height,
            extra,
            samples: (0..width * height).map(|_| AtomicU64::new(0)).collect(),
        };
        let (cell_m, salt) = grid(core, VegetationLayer::Canopy);
        let low = cell_at(
            coverage.origin - Vector2::splat(MAX_CROWN_M),
            VegetationLayer::Canopy,
            cell_m,
        );
        let high = cell_at(
            end * TEXEL_M + Vector2::splat(MAX_CROWN_M),
            VegetationLayer::Canopy,
            cell_m,
        );
        let nx = high.x - low.x + 1;
        let nz = high.z - low.z + 1;
        let edited = core.edits().any_in_cell_range(
            VegetationLayer::Canopy,
            (low.x, high.x),
            (low.z, high.z),
        );
        if edited || core.generator().config.enabled {
            let cover = |i: i32| {
                let cell = VegetationCell {
                    layer: VegetationLayer::Canopy,
                    x: low.x + i % nx,
                    z: low.z + i / nx,
                };
                let (removed, added): (bool, &[Plant]) = if edited {
                    core.edits().cell(cell)
                } else {
                    (false, &[])
                };
                if !removed && let Some(plant) = evaluate_cell(core, cell, cell_m, salt) {
                    coverage.splat(&plant);
                }
                for plant in added {
                    // Authored bushes/rocks occupy the canopy grid but do not make
                    // forest floor.
                    if plant.species < 2 && placement_clear(core, plant.x, plant.z, cell.layer) {
                        coverage.splat(plant);
                    }
                }
            };
            // Godot's main thread builds land cover: shared pool (CODE-17). A background
            // worker's snapshot query runs sequentially (`RENDER-32-D`). OR-ing the samples makes
            // the order irrelevant.
            if core.parallel() {
                crate::thread_pools::install(|| (0..nx * nz).into_par_iter().for_each(cover));
            } else {
                (0..nx * nz).for_each(cover);
            }
        }
        coverage
    }

    fn splat(&self, plant: &Plant) {
        let radius = crown_radius(plant);
        let center = Vector2::new(plant.x, plant.z);
        let low = ((center - Vector2::splat(radius) - self.origin) / TEXEL_M).floor();
        let high = ((center + Vector2::splat(radius) - self.origin) / TEXEL_M).floor();
        for z in (low.y as i32).max(0)..=(high.y as i32).min(self.height as i32 - 1) {
            for x in (low.x as i32).max(0)..=(high.x as i32).min(self.width as i32 - 1) {
                let base = self.origin + Vector2::new(x as f32, z as f32) * TEXEL_M;
                let mut mask = 0;
                for sz in 0..SAMPLES {
                    for sx in 0..SAMPLES {
                        let sample = base + Vector2::new(sx as f32 + 0.5, sz as f32 + 0.5);
                        if sample.distance_squared_to(center) <= radius * radius {
                            mask |= 1u64 << (sz * SAMPLES + sx);
                        }
                    }
                }
                // OR is commutative: overlap is a union, independent of scheduling or order.
                self.samples[z as usize * self.width + x as usize]
                    .fetch_or(mask, Ordering::Relaxed);
            }
        }
    }

    fn byte(&self, index: usize) -> u8 {
        ((self.samples[index].load(Ordering::Relaxed).count_ones() * 255 + 32) / 64) as u8
    }

    /// The mean coverage of each `step x step` square of the patch's own texels (the `span`
    /// it was built for, without its one-texel border), row-major, as bytes rounded like
    /// [`Self::byte`]'s; `None` when `step` does not divide the patch. The backdrop's land cover
    /// (`TERRAIN-41` D1). `O(texels)`.
    pub(super) fn coarse_means(&self, span: f32, step: usize) -> Option<Vec<u8>> {
        let own = (span / TEXEL_M).round() as usize;
        let border = 1 + self.extra;
        if step == 0
            || !own.is_multiple_of(step)
            || self.width < own + 2 * border
            || self.height < own + 2 * border
        {
            return None;
        }
        // `build` starts the grid `border` texels before the patch's world-aligned origin.
        let per_side = own / step;
        let full = (step * step * SAMPLES * SAMPLES) as u32;
        let mut means = Vec::with_capacity(per_side * per_side);
        for coarse_z in 0..per_side {
            for coarse_x in 0..per_side {
                let mut filled = 0u32;
                for z in 0..step {
                    let row =
                        (border + coarse_z * step + z) * self.width + border + coarse_x * step;
                    filled += self.samples[row..row + step]
                        .iter()
                        .map(|sample| sample.load(Ordering::Relaxed).count_ones())
                        .sum::<u32>();
                }
                means.push(((filled * 255 + full / 2) / full) as u8);
            }
        }
        Some(means)
    }

    // The published texels' indices into `samples`, row-major: all but the `extra` ring.
    fn published(&self) -> impl Iterator<Item = usize> + '_ {
        let (e, w) = (self.extra, self.width);
        (e..self.height - e).flat_map(move |z| (e..w - e).map(move |x| z * w + x))
    }

    /// The published texels' bytes, as the bridge's crown cover (tests).
    #[cfg(test)]
    pub(super) fn bytes(&self) -> Vec<u8> {
        self.published().map(|i| self.byte(i)).collect()
    }

    /// The terrain's and the grass's forest floor inputs per published texel,
    /// [`FLOOR_CHANNELS`] bytes each (an RGBA8 texture, `VEG-52`): R the crown cover
    /// ([`Self::byte`]); G the stand, the cover averaged over the 5 x 5 texels around it
    /// ([`Self::stand_sums`]' square), stored as `sqrt(stand)` of the exact mean so the floor's
    /// narrow ramp near 0.015-0.07 spans about 35 levels; B the share of open-canopy classes
    /// among nine taps 12 m apart, each through the floor's border jitter, the class of the 8 m
    /// texel a tap lands in (the biome texture's); A the exposed bedrock at the texel centre
    /// ([`BiomeMap::exposure_at`], `VEG-48`). The shaders took both with 9 taps each per pixel. Needs a build of [`FLOOR_BORDER_TEXELS`].
    /// O(texels * 34), no core reads.
    pub(super) fn floor_bytes(&self, biomes: &BiomeMap) -> Vec<u8> {
        let radius = super::STAND_RADIUS_TEXELS;
        debug_assert!(self.extra >= radius, "the stand mean needs the wider build");
        let stand = self.stand_sums(radius);
        let mut out = Vec::with_capacity(self.samples.len() * FLOOR_CHANNELS);
        for i in self.published() {
            let (x, z) = (i % self.width, i / self.width);
            let centre =
                self.origin + (Vector2::new(x as f32, z as f32) + Vector2::splat(0.5)) * TEXEL_M;
            let mut open = 0u32;
            for j in -1..=1 {
                for k in -1..=1 {
                    let tap = centre + Vector2::new(k as f32, j as f32) * 12.0;
                    open += u32::from(OPEN_CANOPY_CLASSES.contains(&floor_class(biomes, tap)));
                }
            }
            let (filled, capacity) = stand[i];
            out.push(self.byte(i));
            out.push(((filled as f32 / capacity as f32).sqrt() * 255.0).round() as u8);
            out.push(((open * 255 + 4) / 9) as u8);
            out.push((biomes.exposure_at(centre.x, centre.y) * 255.0).round() as u8);
        }
        out
    }

    /// The floor channels ([`Self::floor_bytes`]) in the bridge format, without revisions: the
    /// 3D floor's chunk builds read the field the terrain and the grass draw by.
    pub(super) fn floor_grid(&self, biomes: &BiomeMap) -> VarDictionary {
        self.dictionary(
            PackedByteArray::from(self.floor_bytes(biomes).as_slice()),
            FLOOR_CHANNELS as i32,
        )
    }

    /// The floor channels ([`Self::floor_bytes`]) in the bridge format, with `generations`.
    pub(super) fn floor_payload(&self, bytes: &[u8], generations: [i64; 18]) -> VarDictionary {
        let mut data = self.dictionary(PackedByteArray::from(bytes), FLOOR_CHANNELS as i32);
        data.set(
            "generations",
            PackedInt64Array::from(generations.as_slice()),
        );
        data
    }

    /// The covered share of the whole grid, border texels included, in `[0, 1]` (the sound
    /// ambience's forest level, `SOUND-01`). `O(texels)`.
    pub(super) fn mean(&self) -> f32 {
        if self.samples.is_empty() {
            return 0.0;
        }
        let filled: u64 = self
            .samples
            .iter()
            .map(|sample| u64::from(sample.load(Ordering::Relaxed).count_ones()))
            .sum();
        filled as f32 / (self.samples.len() * SAMPLES * SAMPLES) as f32
    }

    /// Coverage averaged over the `(2 * radius + 1)` texel square around each texel, in the
    /// bridge format. See `stand_bytes`.
    pub(super) fn stand_grid(&self, radius: usize) -> VarDictionary {
        debug_assert_eq!(self.extra, 0);
        self.dictionary(
            PackedByteArray::from(self.stand_bytes(radius).as_slice()),
            1,
        )
    }

    /// Coverage averaged over the `(2 * radius + 1)` texel square around each texel, clamped at
    /// the grid edge. A lone crown fills most of one texel and little of the square; a closed
    /// stand fills both. O(texels * (2 * radius + 1)^2).
    fn stand_bytes(&self, radius: usize) -> Vec<u8> {
        self.stand_sums(radius)
            .into_iter()
            .map(|(filled, capacity)| ((filled * 255 + capacity / 2) / capacity) as u8)
            .collect()
    }

    /// The stand mean's exact parts per texel: the filled cells of the square
    /// ([`Self::stand_bytes`]) and the square's capacity, 64 cells a texel.
    pub(super) fn stand_sums(&self, radius: usize) -> Vec<(u32, u32)> {
        let fill: Vec<u32> = self
            .samples
            .iter()
            .map(|sample| sample.load(Ordering::Relaxed).count_ones())
            .collect();
        (0..fill.len())
            .map(|i| {
                let (x, z) = (i % self.width, i / self.width);
                let xs = x.saturating_sub(radius)..(x + radius + 1).min(self.width);
                let zs = z.saturating_sub(radius)..(z + radius + 1).min(self.height);
                let texels = (xs.len() * zs.len()) as u32;
                let filled: u32 = zs
                    .flat_map(|zz| xs.clone().map(move |xx| zz * self.width + xx))
                    .map(|j| fill[j])
                    .sum();
                (filled, texels * 64)
            })
            .collect()
    }

    // The stand grid's bytes, size and world rectangle, as `stand_grid` publishes them.
    pub(super) fn stand_parts(&self, radius: usize) -> (Vec<u8>, usize, usize, [f32; 4]) {
        let (w, h) = (self.width as f32, self.height as f32);
        let bounds = [self.origin.x, self.origin.y, w * TEXEL_M, h * TEXEL_M];
        (self.stand_bytes(radius), self.width, self.height, bounds)
    }

    // The published grid's dictionary: `channels` bytes a texel.
    fn dictionary(&self, bytes: PackedByteArray, channels: i32) -> VarDictionary {
        let (w, h) = (self.width - 2 * self.extra, self.height - 2 * self.extra);
        let origin = self.origin + Vector2::splat(self.extra as f32 * TEXEL_M);
        let mut data = VarDictionary::new();
        data.set("width", w as i32);
        data.set("height", h as i32);
        data.set("channels", channels);
        data.set("bytes", bytes);
        data.set(
            "world_bounds",
            Vector4::new(origin.x, origin.y, w as f32 * TEXEL_M, h as f32 * TEXEL_M),
        );
        data
    }
}

// Open-canopy taps follow the native samples through the floor's warp.
fn floor_class(biomes: &BiomeMap, at: Vector2) -> Biome {
    let jitter = Vector2::new(
        (at.x * 0.31 + (at.y * 0.23).sin() * 2.0).sin(),
        (at.y * 0.29 + (at.x * 0.19).sin() * 2.0).cos(),
    );
    let p = at + jitter * 3.5;
    biomes.class_at(p.x, p.y)
}

/// A terrain patch's land cover prepared off the main thread (`RENDER-32-M`): the inputs and the
/// revisions are taken with the patch's payload under the core lock ([`Self::take`]), the
/// coverage is built on the payload worker ([`Self::bake`]) from the same snapshot the vegetation
/// jobs query, bit for bit `Coverage::build` over the live core (the tests' oracle), and the
/// bridge dictionary is made at the poll ([`Self::payload`]). The land cover jobs (`RENDER-40`)
/// take and bake it the same way for a patch whose land cover went stale.
pub(crate) struct PatchLandCover {
    inputs: Option<super::world::VegetationPatchInputs>,
    origin: Vector2,
    span: f32,
    generations: [i64; 18],
    coverage: Option<Coverage>,
    // The floor channels, four bytes a published texel ([`Coverage::floor_bytes`]).
    floor: Vec<u8>,
    grass: Vec<u8>,
    slabs: bedrock::Slabs,
}

impl PatchLandCover {
    /// Takes patch `key`'s inputs and revisions. `None` outside the world, or while the roadbed
    /// or the site index is being rebuilt (the renderer then queries on its own). `O(1)` plus
    /// the window's sites, index tiles, fields and edited cells.
    pub(crate) fn take(core: &mut SimCore, key: Vector2i) -> Option<Self> {
        let layout = super::PatchLayout::new(core);
        let origin = layout.origin(key)?;
        let inputs = super::world::VegetationPatchInputs::take(core, origin, layout.span)?;
        Some(Self {
            inputs: Some(inputs),
            origin,
            span: layout.span,
            generations: generations(core, key),
            coverage: None,
            floor: Vec::new(),
            grass: Vec::new(),
            slabs: bedrock::Slabs::default(),
        })
    }

    /// Whether patch `key` lies in the world, where [`Self::take`] answers once the roadbed and
    /// the site index are ready. `O(1)`.
    pub(crate) fn in_world(core: &SimCore, key: Vector2i) -> bool {
        super::PatchLayout::new(core).origin(key).is_some()
    }

    /// The revisions taken with the inputs: the nine (terrain payload, vegetation) pairs.
    pub(crate) fn generations(&self) -> &[i64; 18] {
        &self.generations
    }

    /// Builds the coverage from the taken inputs and drops them. Off the main thread.
    pub(crate) fn bake(&mut self) {
        if let Some(inputs) = self.inputs.take() {
            let coverage =
                Coverage::build_bordered(&inputs, self.origin, self.span, FLOOR_BORDER_TEXELS);
            self.floor = coverage.floor_bytes(inputs.biome_map());
            self.grass = grass::bake(&inputs, self.origin, self.span);
            self.slabs = crate::thread_pools::install(|| {
                bedrock::Slabs::build(&inputs, self.origin, self.span)
            });
            self.coverage = Some(coverage);
        }
    }

    /// The baked coverage's means over `step x step` texel squares
    /// ([`Coverage::coarse_means`]), for the backdrop's land cover; `None` before the bake.
    pub(crate) fn coarse_means(&self, step: usize) -> Option<Vec<u8>> {
        self.coverage.as_ref()?.coarse_means(self.span, step)
    }

    /// The baked texels' crown cover bytes (tests).
    #[cfg(test)]
    pub(super) fn coverage_bytes(&self) -> Vec<u8> {
        self.coverage.as_ref().map(Coverage::bytes).unwrap_or_default()
    }

    /// The baked floor channels (tests).
    #[cfg(test)]
    pub(super) fn floor_bytes(&self) -> &[u8] {
        &self.floor
    }

    /// The bridge dictionary (dimensions, the floor channels' `bytes`, four a texel, world
    /// bounds, revisions), once baked.
    pub(crate) fn payload(&self) -> Option<VarDictionary> {
        let mut data = self
            .coverage
            .as_ref()?
            .floor_payload(&self.floor, self.generations);
        if !self.grass.is_empty() {
            data.set("grass", PackedByteArray::from(self.grass.as_slice()));
        }
        self.slabs.publish(&mut data);
        Some(data)
    }
}

/// Captures existing revisions without creating a coverage revision or changing edit ownership.
pub(super) fn generations(core: &SimCore, key: Vector2i) -> [i64; 18] {
    let mut result = [0; 18];
    for (i, pair) in result.as_chunks_mut::<2>().0.iter_mut().enumerate() {
        let x = key.x + i as i32 % 3 - 1;
        let z = key.y + i as i32 / 3 - 1;
        if x >= 0 && z >= 0 {
            pair[0] = core.terrain_payload_generation_for_patch(x as usize, z as usize) as i64;
            pair[1] = core.vegetation_edits.patch_generation(pack_patch_key(x, z)) as i64;
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid_with(width: usize, height: usize, full: &[usize]) -> Coverage {
        let coverage = Coverage {
            origin: Vector2::ZERO,
            width,
            height,
            extra: 0,
            samples: (0..width * height).map(|_| AtomicU64::new(0)).collect(),
        };
        for &i in full {
            coverage.samples[i].store(u64::MAX, Ordering::Relaxed);
        }
        coverage
    }

    #[test]
    fn stand_cover_keeps_a_lone_crown_open_and_a_stand_closed() {
        // One full texel: the lone crown fills its own texel and 1/25 of the square around it.
        let lone = grid_with(9, 9, &[4 * 9 + 4]);
        assert_eq!(lone.byte(4 * 9 + 4), 255);
        assert_eq!(lone.stand_bytes(2)[4 * 9 + 4], 10);
        // Every texel full: the inside of a stand stays full, and so does its clamped edge.
        let stand = grid_with(9, 9, &(0..81).collect::<Vec<_>>());
        assert!(stand.stand_bytes(2).iter().all(|&byte| byte == 255));
    }

    // Independent oracle: query the renderer's packed products over both patches and their
    // border, then count covered sample points per texel. Never call evaluate_cell or splat.
    fn check_products(core: &SimCore) -> [Coverage; 2] {
        let source_origin = Vector2::new(-544.0, -288.0);
        let products = scatter_layer(
            core,
            source_origin,
            1088.0,
            core.vegetation.canopy_cell_m,
            CANOPY_SALT,
            true,
        );
        let covers = [-510.0, 0.0].map(|x| Coverage::build(core, Vector2::new(x, -255.0), 510.0));
        for cover in &covers {
            for i in 0..cover.samples.len() {
                let base = cover.origin
                    + Vector2::new((i % cover.width) as f32, (i / cover.width) as f32) * 8.0;
                let local: Vec<_> = products
                    .as_chunks::<6>()
                    .0
                    .iter()
                    .filter(|p| {
                        (p[5] as u16 & 3) < 2
                            && (p[0] - base.x - 4.0).abs() < 10.0
                            && (p[2] - base.y - 4.0).abs() < 10.0
                    })
                    .map(|p| {
                        let packed = p[5] as u16;
                        let plant = Plant {
                            x: p[0],
                            z: p[2],
                            yaw: p[3],
                            scale: p[4],
                            species: (packed & 3) as u8,
                            variant: (packed >> SPECIES_BITS) as u8,
                        };
                        (Vector2::new(plant.x, plant.z), crown_radius(&plant))
                    })
                    .collect();
                let mut covered_min = 0;
                let mut covered_max = 0;
                for z in 0..8 {
                    for x in 0..8 {
                        let sample = base + Vector2::new(x as f32 + 0.5, z as f32 + 0.5);
                        // The splat and the packed products can round differently by <0.1 mm.
                        // Only samples within that bound of the circle edge may differ; all
                        // others must agree exactly.
                        let inside = |epsilon: f32| {
                            local.iter().any(|&(center, radius)| {
                                sample.distance_squared_to(center) <= (radius + epsilon).powi(2)
                            })
                        };
                        covered_min += u32::from(inside(-0.0001));
                        covered_max += u32::from(inside(0.0001));
                    }
                }
                let minimum = ((covered_min * 255 + 32) / 64) as u8;
                let maximum = ((covered_max * 255 + 32) / 64) as u8;
                assert!(
                    (minimum..=maximum).contains(&cover.byte(i)),
                    "texel {base:?}"
                );
            }
        }
        // Every shared border texel must agree, including the samples used by bilinear
        // filtering on both sides of the non-8-m-aligned 510 m patch boundary.
        let [left, right] = &covers;
        let offset = ((right.origin.x - left.origin.x) / 8.0) as usize;
        for z in 0..left.height {
            for x in offset..left.width {
                assert_eq!(
                    left.byte(z * left.width + x),
                    right.byte(z * right.width + x - offset)
                );
            }
        }
        covers
    }

    #[test]
    fn coverage_matches_accepted_canopy_across_edits_surfaces_and_patch_boundary() {
        let mut core = crate::nodes::simulation_node::fixtures::vegetation_test_core(Default::default());
        prepare_sites(&mut core);
        let before = check_products(&core);
        assert!(
            before
                .iter()
                .any(|c| (0..c.samples.len()).any(|i| c.byte(i) > 0))
        );
        let layout = PatchLayout::new(&core);
        let key = Vector2i::new(
            (layout.half_w / layout.span) as i32 - 1,
            (layout.half_h / layout.span) as i32,
        );
        let revisions = generations(&core, key);
        assert!(remove_at(&mut core, Vector2::ZERO, 40.0, 0) > 0);
        assert!(add_at(&mut core, Vector2::new(0.25, 1.0), 0));
        assert!(add_at(&mut core, Vector2::new(-2.5, 1.0), 1));
        assert!(add_at(&mut core, Vector2::new(0.0, 15.0), 3));
        assert_ne!(generations(&core, key), revisions);
        let edited = check_products(&core);
        assert!(
            before
                .iter()
                .zip(&edited)
                .any(|(a, b)| (0..a.samples.len()).any(|i| a.byte(i) != b.byte(i)))
        );
        let revisions = generations(&core, key);
        let drained = core.watermap.clone_baseline_depth_dense();
        core.watermap
            .replace_baseline_depth_from_dense(&vec![1.0; drained.len()])
            .unwrap();
        core.bump_terrain_payload_patch_generations(&[(key.x as usize + 1, key.y as usize)]);
        assert_ne!(generations(&core, key), revisions);
        assert!(
            check_products(&core)
                .iter()
                .all(|c| (0..c.samples.len()).all(|i| c.byte(i) == 0))
        );
        core.watermap
            .replace_baseline_depth_from_dense(&drained)
            .unwrap();
        let restored = check_products(&core);
        for (a, b) in edited.iter().zip(&restored) {
            assert!((0..a.samples.len()).all(|i| a.byte(i) == b.byte(i)));
        }
        assert!(remove_at(&mut core, Vector2::ZERO, 1024.0, 0) > 0);
        assert!(
            check_products(&core)
                .iter()
                .all(|c| (0..c.samples.len()).all(|i| c.byte(i) == 0))
        );
        // Saved density can move candidate spacing, never the coverage layout.
        core.vegetation.canopy_cell_m *= 0.5;
        let dense = Coverage::build(&core, Vector2::new(-510.0, -255.0), 510.0);
        assert_eq!(
            (dense.origin, dense.width, dense.height),
            (before[0].origin, before[0].width, before[0].height)
        );
    }
}
