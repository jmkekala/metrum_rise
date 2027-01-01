// SPDX-License-Identifier: GPL-3.0-or-later

//! Baseline water runtime for authored still-water bodies.
//!
//! Water is authored as deterministic lake and open-water fills. The runtime
//! stores only the visible baseline depth above terrain and exposes render-patch
//! snapshots for Godot. Any future river or flow simulation should be designed as
//! a new system rather than extending this baseline renderer with legacy solver
//! state.

use crate::simulation::core::config::WorldConfig;
use crate::simulation::core::sparse_chunk_grid::SparseChunkGrid;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub mod plants;

const DEFAULT_WATER_CHUNK_CELLS: usize = 64;
/// Texels of neighbouring water each render patch depth texture carries beyond its own samples.
pub const WATER_RENDER_PATCH_BORDER_TEXELS: usize = 1;
const WATER_DEBUG_VISIBLE_EPSILON: f32 = 0.001;

/// One deterministic render-patch snapshot of visible water.
#[derive(Clone, Debug, PartialEq)]
pub struct WaterPatchSnapshot {
    /// Patch X index on the render-patch grid.
    pub patch_x: usize,
    /// Patch Z index on the render-patch grid.
    pub patch_z: usize,
    /// Number of owned samples across X without the border ring.
    pub sample_width: usize,
    /// Number of owned samples across Z without the border ring.
    pub sample_height: usize,
    /// Number of texture samples across X including the border ring.
    pub texture_width: usize,
    /// Number of texture samples across Z including the border ring.
    pub texture_height: usize,
    /// Inner owned sample start inside the texture, in texels.
    pub inner_offset_x: usize,
    /// Inner owned sample start inside the texture, in texels.
    pub inner_offset_z: usize,
    /// Patch minimum world-space X in metres.
    pub world_origin_x: f32,
    /// Patch minimum world-space Z in metres.
    pub world_origin_z: f32,
    /// Patch width in world metres.
    pub world_size_x: f32,
    /// Patch height in world metres.
    pub world_size_z: f32,
    /// Row-major visible water depth samples including the border ring.
    pub depth_data: Vec<f32>,
    /// Number of texture samples with visible water depth.
    pub depth_nonzero_count: usize,
}

/// Debug-only depth statistics for one authored water render patch.
pub struct WaterPatchDepthStats {
    /// Number of row-major samples in the patch texture including the border ring.
    pub total_samples: usize,
    /// Number of samples whose authored baseline depth is visibly non-zero.
    pub baseline_nonzero: usize,
    /// Maximum authored baseline depth in metres.
    pub baseline_max: f32,
    /// Sum of authored baseline depth samples in metres.
    pub baseline_sum: f32,
}

#[derive(Clone)]
struct BaselineWaterState {
    depth: Arc<SparseChunkGrid<f32>>,
}

impl BaselineWaterState {
    fn new(width: usize, height: usize, chunk_size: usize) -> Self {
        Self {
            depth: Arc::new(SparseChunkGrid::new(width, height, chunk_size.max(1), 0.0)),
        }
    }

    fn clone_dense(&self) -> Vec<f32> {
        self.depth.clone_dense()
    }

    fn replace_from_dense(&mut self, dense: &[f32]) -> Result<(), String> {
        Arc::make_mut(&mut self.depth).replace_from_dense(dense)
    }
}

/// Water runtime for one world.
///
/// The runtime stores flat authored still-water bodies as baseline depth above
/// terrain. Rendering reads this depth directly; no source/sink, velocity, or
/// flux state is maintained.
#[derive(Clone)]
pub struct WaterSystem {
    /// Grid width in cells (matches terrain width).
    pub width: usize,
    /// Grid height in cells (matches terrain height).
    pub height: usize,
    /// Water sample spacing in metres.
    cell_size: f32,
    /// Authored terrain-chunk span in metres used to derive render-patch ownership.
    chunk_span_m: f32,
    /// Number of terrain intervals owned by one render patch along one axis.
    render_patch_interval_cells: usize,
    baseline: BaselineWaterState,
    /// Render patches whose visible water textures must be refreshed.
    dirty_render_patches: HashSet<(usize, usize)>,
    /// Monotonic allocator for render-patch source revisions.
    render_generation_counter: u64,
    /// Latest source revision for each water render patch.
    render_patch_generations: HashMap<(usize, usize), u64>,
}

impl WaterSystem {
    /// Creates a new, dry water system of the given dimensions.
    pub fn new(width: usize, height: usize) -> Self {
        Self::with_chunking(width, height, 1.0, DEFAULT_WATER_CHUNK_CELLS)
    }

    /// Creates a new water system with an explicit sparse chunk size.
    pub fn with_chunking(width: usize, height: usize, cell_size: f32, chunk_size: usize) -> Self {
        let safe_cell_size = cell_size.max(f32::EPSILON);
        let safe_chunk_size = chunk_size.max(1);
        Self {
            width,
            height,
            cell_size: safe_cell_size,
            chunk_span_m: safe_cell_size * safe_chunk_size.saturating_sub(1) as f32,
            render_patch_interval_cells: safe_chunk_size.saturating_sub(1).max(1),
            baseline: BaselineWaterState::new(width, height, safe_chunk_size),
            dirty_render_patches: HashSet::new(),
            render_generation_counter: 0,
            render_patch_generations: HashMap::new(),
        }
    }

    /// Creates a water system from the current world configuration.
    pub fn from_world_config(config: &WorldConfig) -> Self {
        Self::with_chunking(
            config.terrain_grid_width(),
            config.terrain_grid_height(),
            config.terrain_cell_m,
            config.terrain_storage_chunk_cells(),
        )
        .with_render_chunk_span(config.terrain_render_chunk_span_m())
    }

    fn with_render_chunk_span(mut self, chunk_span_m: f32) -> Self {
        self.chunk_span_m = chunk_span_m.max(self.cell_size);
        self.render_patch_interval_cells =
            render_patch_interval_cells(self.cell_size, self.chunk_span_m);
        self
    }

    /// Whether any baseline depth is stored. O(1), including after clearing or replacing water.
    pub fn has_water(&self) -> bool {
        self.baseline.depth.materialized_chunk_count() != 0
    }

    /// Returns a dense row-major snapshot of baseline water depth above terrain.
    pub fn clone_baseline_depth_dense(&self) -> Vec<f32> {
        self.baseline.clone_dense()
    }

    /// Baseline depth as a shared clone for an undo record: O(1), one `Arc` to the grid. The
    /// next write behind it clones the grid's chunk pointers once (`O(chunks)`) and then copies
    /// only the chunks it touches.
    pub fn baseline_depth_snapshot(&self) -> Arc<SparseChunkGrid<f32>> {
        Arc::clone(&self.baseline.depth)
    }

    /// The address of the baseline depth grid's shared allocation: while a reader holds a
    /// [`Self::baseline_depth_snapshot`], every later write moves the grid to a new allocation,
    /// so an unchanged address means unchanged water (`TERRAIN-41` D1). O(1).
    pub fn baseline_depth_address(&self) -> usize {
        Arc::as_ptr(&self.baseline.depth) as usize
    }

    /// Puts back an undo record's [`Self::baseline_depth_snapshot`] and marks every render patch
    /// dirty, as the dense replacement does. O(1) beyond the patch marks.
    pub fn replace_baseline_depth_from_snapshot(
        &mut self,
        snapshot: Arc<SparseChunkGrid<f32>>,
    ) -> Result<(), String> {
        if !self.baseline.depth.layout_matches(&snapshot) {
            return Err("water snapshot layout differs from the live water".to_owned());
        }
        self.baseline.depth = snapshot;
        self.mark_all_render_patches_dirty();
        Ok(())
    }

    /// Takes over `previous`'s render generations, as a whole replacement of it, and marks every
    /// render patch dirty under a newer one: a patch generation never repeats across a fill
    /// edit's replacement, so a reader holding one (the forest floor, `VEG-64`) sees the change.
    /// O(render patches).
    pub fn succeed(&mut self, previous: &WaterSystem) {
        self.render_generation_counter = previous.render_generation_counter;
        self.mark_all_render_patches_dirty();
    }

    /// Replaces the baseline water depth buffer from a dense row-major snapshot.
    pub fn replace_baseline_depth_from_dense(
        &mut self,
        dense: &[f32],
    ) -> Result<(), String> {
        self.baseline.replace_from_dense(dense)?;
        self.mark_all_render_patches_dirty();
        Ok(())
    }

    /// The baseline depth grid, for a reader comparing new depths with the stored ones. O(1).
    pub fn baseline_depth_grid(&self) -> &SparseChunkGrid<f32> {
        &self.baseline.depth
    }

    /// Writes changed depth samples in place (`(row-major sample index, depth)`) and marks
    /// dirty, under one new render generation, exactly the render patches whose texture (owned
    /// samples and border ring) holds a written sample; every other patch keeps its generation
    /// and its dirtiness (`TERRAIN-38`). Nothing changes for an empty `writes`. O(writes +
    /// chunks a default write reached x chunk samples), plus `O(chunks)` pointer copies once
    /// when a reader still shares the grid (an undo record, a published water copy).
    pub fn write_baseline_depth_samples(&mut self, writes: &[(usize, f32)]) {
        if writes.is_empty() {
            return;
        }
        let width = self.width;
        Arc::make_mut(&mut self.baseline.depth).set_many(
            writes
                .iter()
                .map(|&(index, depth)| (index % width, index / width, depth)),
        );
        self.render_generation_counter = self.render_generation_counter.wrapping_add(1).max(1);
        let generation = self.render_generation_counter;
        let interval = self.render_patch_interval_cells;
        let (cols, rows) = (self.render_patch_cols(), self.render_patch_rows());
        for &(index, _) in writes {
            for patch_z in texel_patches(index / width, interval, rows) {
                for patch_x in texel_patches(index % width, interval, cols) {
                    self.dirty_render_patches.insert((patch_x, patch_z));
                    self.render_patch_generations
                        .insert((patch_x, patch_z), generation);
                }
            }
        }
    }

    /// Returns the full water-map extent in metres.
    pub fn world_size(&self) -> (f32, f32) {
        (
            (self.width.saturating_sub(1)) as f32 * self.cell_size,
            (self.height.saturating_sub(1)) as f32 * self.cell_size,
        )
    }

    /// Returns the number of render patches across the X axis.
    pub fn render_patch_cols(&self) -> usize {
        if self.width <= 1 {
            1
        } else {
            (self.width - 1).div_ceil(self.render_patch_interval_cells)
        }
    }

    /// Returns the number of render patches across the Z axis.
    pub fn render_patch_rows(&self) -> usize {
        if self.height <= 1 {
            1
        } else {
            (self.height - 1).div_ceil(self.render_patch_interval_cells)
        }
    }

    /// The terrain intervals one render patch spans along each axis; patch `p` owns samples
    /// `p * interval ..= (p + 1) * interval` (clamped to the grid).
    pub fn render_patch_interval_cells(&self) -> usize {
        self.render_patch_interval_cells
    }

    /// Returns the current set of dirty water render patches.
    pub fn dirty_render_patches(&self) -> &HashSet<(usize, usize)> {
        &self.dirty_render_patches
    }

    /// Returns the current source revision for one water render patch.
    pub fn render_patch_generation(&self, patch_x: usize, patch_z: usize) -> u64 {
        self.render_patch_generations
            .get(&(patch_x, patch_z))
            .copied()
            .unwrap_or(0)
    }

    /// Returns the current global water payload revision.
    pub fn render_generation(&self) -> u64 {
        self.render_generation_counter
    }

    /// Returns sorted dirty patch keys paired with their source revisions.
    pub fn dirty_render_patch_states(&self) -> Vec<(usize, usize, u64)> {
        let mut states = self
            .dirty_render_patches
            .iter()
            .map(|&(patch_x, patch_z)| {
                (
                    patch_x,
                    patch_z,
                    self.render_patch_generation(patch_x, patch_z),
                )
            })
            .collect::<Vec<_>>();
        states.sort_unstable();
        states
    }

    /// Returns the owned sample bounds for one render patch, excluding its render border ring.
    pub fn render_patch_owned_sample_bounds(
        &self,
        patch_x: usize,
        patch_z: usize,
    ) -> Option<(usize, usize, usize, usize)> {
        self.render_patch_sample_bounds(patch_x, patch_z)
    }

    /// Acknowledges one rendered patch only when the renderer consumed its current revision.
    pub fn acknowledge_render_patch(
        &mut self,
        patch_x: usize,
        patch_z: usize,
        generation: u64,
    ) -> bool {
        if self.render_patch_generation(patch_x, patch_z) != generation {
            return false;
        }
        self.dirty_render_patches.remove(&(patch_x, patch_z))
    }

    /// Returns one visible-water render patch aligned to the terrain render grid.
    pub fn visible_patch_snapshot(
        &self,
        patch_x: usize,
        patch_z: usize,
    ) -> Option<WaterPatchSnapshot> {
        let (start_x, end_x, start_z, end_z) = self.render_patch_sample_bounds(patch_x, patch_z)?;
        let sample_width = end_x - start_x + 1;
        let sample_height = end_z - start_z + 1;
        let texture_width = sample_width + WATER_RENDER_PATCH_BORDER_TEXELS * 2;
        let texture_height = sample_height + WATER_RENDER_PATCH_BORDER_TEXELS * 2;
        let mut depth_data = vec![0.0_f32; texture_width * texture_height];
        let mut depth_nonzero_count = 0;

        for local_z in 0..texture_height {
            let sample_z = border_source_index(
                start_z,
                local_z,
                WATER_RENDER_PATCH_BORDER_TEXELS,
                self.height,
            );
            for local_x in 0..texture_width {
                let sample_x = border_source_index(
                    start_x,
                    local_x,
                    WATER_RENDER_PATCH_BORDER_TEXELS,
                    self.width,
                );
                let flat_idx = local_z * texture_width + local_x;
                let depth = self.visible_depth_at(sample_x, sample_z);
                if depth > WATER_DEBUG_VISIBLE_EPSILON {
                    depth_nonzero_count += 1;
                }
                depth_data[flat_idx] = depth;
            }
        }

        let (world_origin_x, world_origin_z) = self.grid_to_world_coords(start_x, start_z);
        let world_size_x = (sample_width.saturating_sub(1)) as f32 * self.cell_size;
        let world_size_z = (sample_height.saturating_sub(1)) as f32 * self.cell_size;
        Some(WaterPatchSnapshot {
            patch_x,
            patch_z,
            sample_width,
            sample_height,
            texture_width,
            texture_height,
            inner_offset_x: WATER_RENDER_PATCH_BORDER_TEXELS,
            inner_offset_z: WATER_RENDER_PATCH_BORDER_TEXELS,
            world_origin_x,
            world_origin_z,
            world_size_x,
            world_size_z,
            depth_data,
            depth_nonzero_count,
        })
    }

    /// Returns debug-only authored depth statistics for one render patch.
    pub fn patch_depth_stats(
        &self,
        patch_x: usize,
        patch_z: usize,
    ) -> Option<WaterPatchDepthStats> {
        let (start_x, end_x, start_z, end_z) = self.render_patch_sample_bounds(patch_x, patch_z)?;
        let sample_width = end_x - start_x + 1;
        let sample_height = end_z - start_z + 1;
        let texture_width = sample_width + WATER_RENDER_PATCH_BORDER_TEXELS * 2;
        let texture_height = sample_height + WATER_RENDER_PATCH_BORDER_TEXELS * 2;

        let mut stats = WaterPatchDepthStats {
            total_samples: texture_width * texture_height,
            baseline_nonzero: 0,
            baseline_max: 0.0,
            baseline_sum: 0.0,
        };

        for local_z in 0..texture_height {
            let sample_z = border_source_index(
                start_z,
                local_z,
                WATER_RENDER_PATCH_BORDER_TEXELS,
                self.height,
            );
            for local_x in 0..texture_width {
                let sample_x = border_source_index(
                    start_x,
                    local_x,
                    WATER_RENDER_PATCH_BORDER_TEXELS,
                    self.width,
                );
                let baseline_depth = self.baseline.depth.get(sample_x, sample_z);
                if baseline_depth > WATER_DEBUG_VISIBLE_EPSILON {
                    stats.baseline_nonzero += 1;
                }
                stats.baseline_max = stats.baseline_max.max(baseline_depth);
                stats.baseline_sum += baseline_depth;
            }
        }

        Some(stats)
    }

    /// Returns the visible water depth along the world-edge perimeter loop.
    pub fn border_loop_depths(&self) -> Vec<f32> {
        if self.width < 2 || self.height < 2 {
            return Vec::new();
        }

        let mut depths = Vec::with_capacity(self.width * 2 + self.height * 2 - 4);
        for x in 0..self.width {
            depths.push(self.visible_depth_at(x, 0));
        }
        for z in 1..self.height {
            depths.push(self.visible_depth_at(self.width - 1, z));
        }
        for x in (0..self.width.saturating_sub(1)).rev() {
            depths.push(self.visible_depth_at(x, self.height - 1));
        }
        for z in (1..self.height.saturating_sub(1)).rev() {
            depths.push(self.visible_depth_at(0, z));
        }
        depths
    }

    /// Converts one world-space position to the nearest in-bounds water cell.
    pub fn world_to_grid_cell_clamped(&self, world_x: f32, world_z: f32) -> (usize, usize) {
        let (world_w, world_h) = self.world_size();
        let half_w = world_w * 0.5;
        let half_h = world_h * 0.5;
        let grid_x = ((world_x + half_w) / self.cell_size)
            .round()
            .clamp(0.0, (self.width.saturating_sub(1)) as f32) as usize;
        let grid_z = ((world_z + half_h) / self.cell_size)
            .round()
            .clamp(0.0, (self.height.saturating_sub(1)) as f32) as usize;
        (grid_x, grid_z)
    }

    /// Returns whether a sampled roadbed corridor touches visible authored water.
    ///
    /// Sampling uses a fixed quarter-cell lattice over the candidate footprint. Complexity is
    /// `O(ceil(length / step) * ceil(width / step))` with no allocation, where `step` is bounded
    /// to `0.5..=3.0 m`; the query exits on the first visible-water sample.
    pub fn road_corridor_overlaps_visible_water(
        &self,
        points: &[godot::prelude::Vector3],
        half_width_m: f32,
    ) -> bool {
        if points.len() < 2 || self.width == 0 || self.height == 0 {
            return false;
        }

        let sample_step_m = (self.cell_size * 0.25).clamp(0.5, 3.0);
        let half_width_m = half_width_m.max(0.0);
        let lateral_steps = ((half_width_m * 2.0) / sample_step_m).ceil().max(1.0) as usize;

        for pair in points.windows(2) {
            let dx = pair[1].x - pair[0].x;
            let dz = pair[1].z - pair[0].z;
            let length_m = dx.hypot(dz);
            if length_m <= f32::EPSILON {
                continue;
            }
            let lateral_x = -dz / length_m;
            let lateral_z = dx / length_m;
            let longitudinal_steps = (length_m / sample_step_m).ceil().max(1.0) as usize;

            for along_idx in 0..=longitudinal_steps {
                let along_t = along_idx as f32 / longitudinal_steps as f32;
                let center_x = pair[0].x + dx * along_t;
                let center_z = pair[0].z + dz * along_t;
                for lateral_idx in 0..=lateral_steps {
                    let lateral_t = lateral_idx as f32 / lateral_steps as f32;
                    let offset_m = -half_width_m + half_width_m * 2.0 * lateral_t;
                    if self.visible_depth_world(
                        center_x + lateral_x * offset_m,
                        center_z + lateral_z * offset_m,
                    ) > WATER_DEBUG_VISIBLE_EPSILON
                    {
                        return true;
                    }
                }
            }
        }
        false
    }

    fn grid_to_world_coords(&self, grid_x: usize, grid_z: usize) -> (f32, f32) {
        let (world_w, world_h) = self.world_size();
        let half_w = world_w * 0.5;
        let half_h = world_h * 0.5;
        (
            grid_x as f32 * self.cell_size - half_w,
            grid_z as f32 * self.cell_size - half_h,
        )
    }

    fn mark_all_render_patches_dirty(&mut self) {
        self.render_generation_counter = self.render_generation_counter.wrapping_add(1).max(1);
        let generation = self.render_generation_counter;
        for patch_z in 0..self.render_patch_rows() {
            for patch_x in 0..self.render_patch_cols() {
                self.dirty_render_patches.insert((patch_x, patch_z));
                self.render_patch_generations
                    .insert((patch_x, patch_z), generation);
            }
        }
    }

    fn render_patch_sample_bounds(
        &self,
        patch_x: usize,
        patch_z: usize,
    ) -> Option<(usize, usize, usize, usize)> {
        if patch_x >= self.render_patch_cols() || patch_z >= self.render_patch_rows() {
            return None;
        }

        let start_x = patch_x * self.render_patch_interval_cells;
        let start_z = patch_z * self.render_patch_interval_cells;
        let end_x = (start_x + self.render_patch_interval_cells).min(self.width.saturating_sub(1));
        let end_z = (start_z + self.render_patch_interval_cells).min(self.height.saturating_sub(1));
        Some((start_x, end_x, start_z, end_z))
    }

    fn visible_depth_at(&self, grid_x: usize, grid_z: usize) -> f32 {
        self.baseline.depth.get(grid_x, grid_z)
    }

    /// Bilinearly samples authored visible depth; returns zero outside the world.
    pub fn visible_depth_world(&self, world_x: f32, world_z: f32) -> f32 {
        depth_at_world(
            [self.width, self.height],
            self.cell_size,
            &self.baseline.depth,
            world_x,
            world_z,
        )
    }

    /// The water surface the renderer draws over a world XZ point: the mean of `ground + depth`
    /// over the wet corners of the sample cell holding it, `ground` giving a sample's terrain
    /// height by grid index (water.gdshader draws a shoreline cell whole at its wet samples'
    /// level). `None` where no corner is wet or the point lies outside the world. `O(1)`.
    pub fn visible_surface_world(
        &self,
        world_x: f32,
        world_z: f32,
        ground: impl Fn(usize, usize) -> f32,
    ) -> Option<f32> {
        surface_at_world(
            [self.width, self.height],
            self.cell_size,
            &self.baseline.depth,
            (world_x, world_z),
            ground,
        )
    }

    /// Whether visible authored water stands at a world XZ point: the corridor check's test
    /// ([`Self::road_corridor_overlaps_visible_water`]) at one point. `O(1)`.
    pub fn visible_water_at(&self, world_x: f32, world_z: f32) -> bool {
        self.visible_depth_world(world_x, world_z) > WATER_DEBUG_VISIBLE_EPSILON
    }

    /// The authored visible depth alone, sharing its grid in `O(1)`: what a reader off the
    /// simulation lock samples (`RENDER-32-D`, the vegetation snapshot).
    pub fn visible_depth(&self) -> VisibleDepth {
        VisibleDepth {
            width: self.width,
            height: self.height,
            cell_size: self.cell_size,
            depth: Arc::clone(&self.baseline.depth),
        }
    }
}

/// The authored visible depth of a [`WaterSystem`], shared ([`WaterSystem::visible_depth`]).
#[derive(Clone)]
pub struct VisibleDepth {
    width: usize,
    height: usize,
    cell_size: f32,
    depth: Arc<SparseChunkGrid<f32>>,
}

impl VisibleDepth {
    /// [`WaterSystem::visible_depth_world`]: bilinear, zero outside the world.
    pub fn at_world(&self, world_x: f32, world_z: f32) -> f32 {
        depth_at_world(
            [self.width, self.height],
            self.cell_size,
            &self.depth,
            world_x,
            world_z,
        )
    }

    /// [`WaterSystem::visible_surface_world`] over the shared depth.
    pub fn surface_at_world(
        &self,
        world_x: f32,
        world_z: f32,
        ground: impl Fn(usize, usize) -> f32,
    ) -> Option<f32> {
        surface_at_world(
            [self.width, self.height],
            self.cell_size,
            &self.depth,
            (world_x, world_z),
            ground,
        )
    }
}

// The drawn water surface at a world position ([`WaterSystem::visible_surface_world`]).
fn surface_at_world(
    [width, height]: [usize; 2],
    cell_size: f32,
    depth: &SparseChunkGrid<f32>,
    (world_x, world_z): (f32, f32),
    ground: impl Fn(usize, usize) -> f32,
) -> Option<f32> {
    let (max_x, max_z) = (width.saturating_sub(1), height.saturating_sub(1));
    let (world_w, world_h) = (max_x as f32 * cell_size, max_z as f32 * cell_size);
    let grid_x = (world_x + world_w * 0.5) / cell_size;
    let grid_z = (world_z + world_h * 0.5) / cell_size;
    if !(0.0..=max_x as f32).contains(&grid_x) || !(0.0..=max_z as f32).contains(&grid_z) {
        return None;
    }
    let (x0, z0) = (grid_x as usize, grid_z as usize);
    let (x1, z1) = ((x0 + 1).min(max_x), (z0 + 1).min(max_z));
    let (mut sum, mut wet) = (0.0, 0.0);
    for (x, z) in [(x0, z0), (x1, z0), (x0, z1), (x1, z1)] {
        let depth = depth.get(x, z);
        if depth > WATER_DEBUG_VISIBLE_EPSILON {
            sum += ground(x, z) + depth;
            wet += 1.0;
        }
    }
    (wet > 0.0).then(|| sum / wet)
}

// Bilinear authored depth at a world position, zero outside the world.
fn depth_at_world(
    [width, height]: [usize; 2],
    cell_size: f32,
    depth: &SparseChunkGrid<f32>,
    world_x: f32,
    world_z: f32,
) -> f32 {
    let world_w = (width.saturating_sub(1)) as f32 * cell_size;
    let world_h = (height.saturating_sub(1)) as f32 * cell_size;
    let grid_x = (world_x + world_w * 0.5) / cell_size;
    let grid_z = (world_z + world_h * 0.5) / cell_size;
    let max_x = width.saturating_sub(1) as f32;
    let max_z = height.saturating_sub(1) as f32;
    if grid_x < 0.0 || grid_z < 0.0 || grid_x > max_x || grid_z > max_z {
        return 0.0;
    }

    let x0 = grid_x.floor() as usize;
    let z0 = grid_z.floor() as usize;
    let x1 = (x0 + 1).min(width.saturating_sub(1));
    let z1 = (z0 + 1).min(height.saturating_sub(1));
    let tx = grid_x - x0 as f32;
    let tz = grid_z - z0 as f32;
    let depth_00 = depth.get(x0, z0);
    let depth_10 = depth.get(x1, z0);
    let depth_01 = depth.get(x0, z1);
    let depth_11 = depth.get(x1, z1);
    let top = depth_00 + (depth_10 - depth_00) * tx;
    let bottom = depth_01 + (depth_11 - depth_01) * tx;
    top + (bottom - top) * tz
}

fn render_patch_interval_cells(cell_size: f32, chunk_span_m: f32) -> usize {
    ((chunk_span_m / cell_size.max(f32::EPSILON)).round() as usize).max(1)
}

// The patches along one axis whose texture reads sample `coord`: patch `p` reads
// `p * interval - 1 ..= p * interval + interval + 1`, clamped to the grid (its owned span and the
// border ring, `border_source_index`), so `p` runs from `ceil((coord - 1 - interval) / interval)`
// to `(coord + 1) / interval`, within the patch count.
fn texel_patches(coord: usize, interval: usize, count: usize) -> std::ops::RangeInclusive<usize> {
    let first = coord.saturating_sub(1 + interval).div_ceil(interval);
    let last = ((coord + 1) / interval).min(count.saturating_sub(1));
    first..=last
}

// Border texels hold the neighbouring patch's real samples, clamped only at the world edge, as
// terrain height textures do. The water shader smooths the surface over adjacent texels and pairs
// these depths with the terrain border; repeating the patch's own edge depth instead gave each
// side of a seam a different surface height and opened a sliver between them.
fn border_source_index(
    start: usize,
    bordered_index: usize,
    border_texels: usize,
    sample_limit: usize,
) -> usize {
    (start + bordered_index)
        .saturating_sub(border_texels)
        .min(sample_limit.saturating_sub(1))
}

#[cfg(test)]
mod tests {
    use super::WaterSystem;
    use std::collections::HashSet;

    #[test]
    fn visible_patch_snapshot_uses_chunk_local_baseline_depth() {
        let mut water = WaterSystem::with_chunking(9, 9, 10.0, 4).with_render_chunk_span(30.0);
        let mut baseline = vec![0.0; 81];
        baseline[3 + 3 * 9] = 5.0;
        // Owned by patch (0,0); patch (1,1) sees it only through its border ring.
        baseline[2 + 2 * 9] = 7.0;
        water
            .replace_baseline_depth_from_dense(&baseline)
            .expect("baseline depth dimensions should match");

        let patch = water
            .visible_patch_snapshot(1, 1)
            .expect("patch (1,1) should exist on a 9x9 water grid");

        assert_eq!(patch.patch_x, 1);
        assert_eq!(patch.patch_z, 1);
        assert_eq!(patch.sample_width, 4);
        assert_eq!(patch.sample_height, 4);
        assert_eq!(patch.texture_width, 6);
        assert_eq!(patch.texture_height, 6);
        assert_eq!(patch.inner_offset_x, 1);
        assert_eq!(patch.inner_offset_z, 1);
        assert!((patch.world_origin_x + 10.0).abs() < 0.0001);
        assert!((patch.world_origin_z + 10.0).abs() < 0.0001);
        assert!((patch.world_size_x - 30.0).abs() < 0.0001);
        assert!((patch.world_size_z - 30.0).abs() < 0.0001);
        // The border holds the neighbouring sample, not a copy of this patch's edge.
        assert_eq!(patch.depth_data[0], 7.0);
        assert_eq!(patch.depth_data[1], 0.0);
        assert_eq!(patch.depth_data[patch.texture_width + 1], 5.0);
        assert_eq!(patch.depth_nonzero_count, 2);

        let stats = water
            .patch_depth_stats(1, 1)
            .expect("patch (1,1) should exist on a 9x9 water grid");

        assert_eq!(stats.total_samples, 36);
        assert_eq!(stats.baseline_nonzero, 2);
        assert!((stats.baseline_max - 7.0).abs() < 0.0001);
        assert!((stats.baseline_sum - 12.0).abs() < 0.0001);
    }

    #[test]
    fn replacing_baseline_depth_marks_all_render_patches_dirty() {
        let mut water = WaterSystem::with_chunking(17, 17, 10.0, 4).with_render_chunk_span(30.0);
        let mut baseline = vec![0.0; 17 * 17];
        baseline[3 + 3 * 17] = 1.0;

        water
            .replace_baseline_depth_from_dense(&baseline)
            .expect("baseline depth dimensions should match");

        let dirty: HashSet<(usize, usize)> = water.dirty_render_patches().iter().copied().collect();
        assert_eq!(
            dirty.len(),
            water.render_patch_cols() * water.render_patch_rows()
        );
    }

    #[test]
    fn stale_acknowledgement_preserves_newer_water_patch_dirtiness() {
        let mut water = WaterSystem::with_chunking(9, 9, 10.0, 4).with_render_chunk_span(30.0);
        let baseline = vec![1.0; 81];
        water
            .replace_baseline_depth_from_dense(&baseline)
            .expect("baseline depth dimensions should match");
        let stale_generation = water.render_patch_generation(0, 0);

        water
            .replace_baseline_depth_from_dense(&baseline)
            .expect("second baseline update should advance the revision");
        assert!(!water.acknowledge_render_patch(0, 0, stale_generation));
        assert!(water.dirty_render_patches().contains(&(0, 0)));

        let current_generation = water.render_patch_generation(0, 0);
        assert!(water.acknowledge_render_patch(0, 0, current_generation));
        assert!(!water.dirty_render_patches().contains(&(0, 0)));
    }
}
