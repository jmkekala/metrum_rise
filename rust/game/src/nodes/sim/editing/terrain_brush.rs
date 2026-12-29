// SPDX-License-Identifier: GPL-3.0-or-later

//! Gameplay brush path sampling, local terrain protection and stroke history.

use super::SlopeAnchors;
use crate::nodes::sim::core::SimCore;
use crate::simulation::core::sparse_chunk_grid::SparseChunkGrid;
use crate::simulation::terrain::{TerrainSystem, rect_clip::clip_triangle_to_rect};
use godot::prelude::{Vector2, Vector3};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

mod slump;

const MAX_DAB_INTERVAL_SEC: f64 = 1.0 / 240.0;
const RAISE_PER_DIAMETER: [f32; 3] = [0.03, 0.10, 0.30];
// The fastest Raise and Lower, metres a second at the centre: a 200 m Strong brush otherwise
// moved 60 m in a second (`TERRAIN-108`).
const MAX_RAISE_M_S: f32 = 16.0;
// The most one Raise or Lower stroke changes the ground, as a share of the diameter, and the part
// of it after which the brush slows down towards it. Another stroke goes on from there.
const MAX_CHANGE_PER_DIAMETER: f32 = 0.35;
const CHANGE_EASE_FROM: f32 = 0.6;
// Smooth averages the ground within this share of the radius.
const SMOOTH_REACH: f32 = 0.25;
const TARGET_SECONDS: [f32; 3] = [2.0, 0.7, 0.2];
// The share of a target mode's radius (Flatten, Smooth, Ramp) that takes full weight, so a held
// stroke reaches its target across that inner disc (`TERRAIN-67`, decision D1).
const TARGET_INNER_SHARE: f32 = 0.6;
const ROAD: u8 = 1;
const BUILDING: u8 = 2;
const FIELD: u8 = 8;
const OUTSIDE: i32 = 16;
const WATER: i32 = 32;
const ALL_PROTECTED: i32 = 64;

type GridRect = [usize; 4];
/// A building's stable handle, which a re-seat's undo record keys its old height by.
pub(crate) type BuildingHandle =
    crate::simulation::core::handles::Handle<crate::simulation::buildings::allocator::Building>;
type PatchKey = (usize, usize);

/// The five gameplay brush modes, in palette order.
#[derive(Clone, Copy)]
pub(crate) enum TerrainBrushMode {
    /// Increase the source height.
    Raise,
    /// Decrease the source height.
    Lower,
    /// Approach the height captured at press.
    Flatten,
    /// Approach the local source-height average.
    Smooth,
    /// Approach the clamped linear grade between two captured anchors.
    Ramp,
}

impl TerrainBrushMode {
    /// Decodes the gameplay palette index at the Godot boundary.
    pub(crate) fn from_index(index: i32) -> Option<Self> {
        Some(match index {
            0 => Self::Raise,
            1 => Self::Lower,
            2 => Self::Flatten,
            3 => Self::Smooth,
            4 => Self::Ramp,
            _ => return None,
        })
    }
}

/// The source samples of the changed rectangle in both history directions.
pub(crate) struct TerrainStrokeHeights {
    bounds: GridRect,
    before: Arc<[f32]>,
    after: Arc<[f32]>,
    /// Whether the roads moved with the ground ("Roads follow"), so a redo moves them again.
    pub(crate) roads_follow: bool,
}

impl TerrainStrokeHeights {
    /// Shares the recorded samples with the inverse action on the other history stack.
    pub(crate) fn inverse(&self) -> Self {
        Self {
            bounds: self.bounds,
            before: Arc::clone(&self.after),
            after: Arc::clone(&self.before),
            roads_follow: self.roads_follow,
        }
    }

    /// The source height change from `before` to `after` at world `(x, z)`, in metres:
    /// bilinear over the recorded samples as the terrain samples heights, zero where none of
    /// the four samples around the point changed. O(1).
    pub(crate) fn delta_m(&self, terrain: &TerrainSystem, x: f32, z: f32) -> f32 {
        let [x0, z0, x1, z1] = self.bounds;
        let width = x1 - x0 + 1;
        let sample = |i: i64, j: i64| -> f32 {
            if i < x0 as i64 || i > x1 as i64 || j < z0 as i64 || j > z1 as i64 {
                return 0.0;
            }
            let k = (j as usize - z0) * width + (i as usize - x0);
            self.after[k] - self.before[k]
        };
        let (gx, gz) = terrain.world_to_grid_coords(x, z);
        let (fx, fz) = (gx.floor(), gz.floor());
        let (i, j) = (fx as i64, fz as i64);
        let (tx, tz) = (gx - fx, gz - fz);
        let row = |j| sample(i, j) * (1.0 - tx) + sample(i + 1, j) * tx;
        row(j) * (1.0 - tz) + row(j + 1) * tz
    }
    /// Bytes of persisted sample data, excluding the history record and slice headers.
    #[cfg(test)]
    pub(in crate::nodes::sim) fn sample_bytes(&self) -> usize {
        (self.before.len() + self.after.len()) * size_of::<f32>()
    }
}

/// One reusable texture-sized window of protected source samples, in row-major order.
#[derive(Default)]
pub(crate) struct TerrainProtection {
    key: Option<([i32; 2], usize, [u64; 6])>,
    /// Location of the first sample in grid coordinates, including off-world padding.
    pub(crate) origin: [i32; 2],
    /// Width and height of the square mask.
    pub(crate) side: usize,
    /// Protection kinds at each sample, with zero for free ground.
    pub(crate) samples: Vec<u8>,
    /// Changes when the mask is regenerated.
    pub(crate) revision: u64,
}

impl TerrainProtection {
    fn at(&self, x: usize, z: usize) -> u8 {
        let i = x as i32 - self.origin[0];
        let j = z as i32 - self.origin[1];
        self.samples[j as usize * self.side + i as usize]
    }
}

/// A held stroke's live change for the renderer (`TERRAIN-74`), from
/// [`SimCore::game_terrain_stroke_change`]: the live height minus the pre-stroke height per
/// source sample, rows along +z, over the stroke's changed rectangle and one sample of zeros
/// around it (clamped to the grid).
pub(crate) struct TerrainStrokeChange<'a> {
    /// World XZ of the first sample, metres.
    pub(crate) origin: [f32; 2],
    /// Sample spacing, metres.
    pub(crate) cell_m: f32,
    /// Samples along x and z.
    pub(crate) size: [usize; 2],
    /// The changes, `size[0] * size[1]`.
    pub(crate) samples: &'a [f32],
}

#[derive(Clone, Copy)]
struct TerrainDab {
    mode: TerrainBrushMode,
    radius: f32,
    speed: f32,
    target: f32,
    anchors: SlopeAnchors,
}

/// The frozen settings, cursor and local journal of an open gameplay stroke.
pub(crate) struct GameTerrainStroke {
    dab: TerrainDab,
    // "Roads follow" as it stood at press.
    roads_follow: bool,
    cursor: Vector2,
    /// The source revision published to asynchronous terrain readers until release.
    pub(crate) published_source_generation: u64,
    // The source as it stood at press: the shared terrain copy the press published, which the
    // stroke freezes until release (`terrain_copy_key`). O(1) reads, nothing grows per dab.
    original: Arc<TerrainSystem>,
    bounds: Option<GridRect>,
    patch_scratch: Vec<PatchKey>,
    visual_patches: HashSet<PatchKey>,
    affected_patches: HashMap<PatchKey, GridRect>,
    // The live change over `bounds` grown by a sample, rebuilt for each frame that changed
    // samples (`SimCore::game_terrain_stroke_change`); kept, so a frame allocates only when the
    // rectangle grows.
    change: Vec<f32>,
    // Smooth's targets, each averaged once: the pre-stroke ground does not change.
    averages: HashMap<(usize, usize), f32>,
    // The samples the slump has yet to visit, reused.
    settling: Vec<[usize; 2]>,
}

fn union([x0, z0, x1, z1]: GridRect, [a0, b0, a1, b1]: GridRect) -> GridRect {
    [x0.min(a0), z0.min(b0), x1.max(a1), z1.max(b1)]
}

fn include(bounds: &mut Option<GridRect>, rect: GridRect) {
    *bounds = Some(bounds.map_or(rect, |old| union(old, rect)));
}

impl GameTerrainStroke {
    fn sweep(&mut self, core: &mut SimCore, end: Vector2, elapsed: f64) -> i32 {
        // Integrate this input segment in full. Limit both the travel and the elapsed time
        // represented by each midpoint dab, even when one frame delivers a long segment.
        let start = self.cursor;
        let travel = f64::from(start.distance_to(end) / (self.dab.radius * 0.25));
        let count = (elapsed / MAX_DAB_INTERVAL_SEC).max(travel).ceil() as u32;
        let strength = self.dab.speed * (elapsed / f64::from(count)) as f32;
        let mut status = 0;
        let mut moved = None;
        for part in 0..count {
            let fraction = (part as f32 + 0.5) / count as f32;
            let (dab, rect) = self.apply(core, start.lerp(end, fraction), strength);
            status |= dab;
            if let Some(rect) = rect {
                include(&mut moved, rect);
            }
        }
        if let Some(rect) = moved {
            self.settle(core, rect);
        }
        self.cursor = end;
        status
    }

    // Lets the ground this frame moved slump to the slope loose earth holds (`TERRAIN-108`).
    fn settle(&mut self, core: &mut SimCore, rect: GridRect) {
        let [x0, z0, x1, z1] = world_bounds(&core.heightmap, rect);
        let reach = Vector2::new(5.0, 5.0) * self.dab.radius;
        let reserved = core.protection_in_rect(
            Vector2::new(x0, z0) - reach,
            Vector2::new(x1, z1) + reach,
            u8::MAX,
        );
        let settled = slump::settle(core, &self.original, reserved, rect, &mut self.settling);
        if let Some(rect) = settled {
            self.record_changes(&mut core.heightmap, rect);
        }
    }

    // A Raise or Lower step slowed down near the most the stroke may change the ground.
    fn eased(&self, change: f32, step: f32) -> f32 {
        let most = MAX_CHANGE_PER_DIAMETER * self.dab.radius * 2.0;
        let left = most - change.max(0.0);
        (step * (left / (most * (1.0 - CHANGE_EASE_FROM))).clamp(0.0, 1.0)).min(left.max(0.0))
    }

    // Returns the dab's protection status and the rectangle of the samples it moved.
    fn apply(&mut self, core: &mut SimCore, pos: Vector2, amount: f32) -> (i32, Option<GridRect>) {
        let Some((center, radius)) = core.game_terrain_brush_grid(pos, self.dab.radius) else {
            return (OUTSIDE, None);
        };
        core.update_game_terrain_protection(center, radius + 0.5);
        let mut changed = None;
        let mut protected = 0;
        let mut free = false;
        let weight = match self.dab.mode {
            TerrainBrushMode::Raise | TerrainBrushMode::Lower => brush_weight,
            _ => target_weight,
        };
        let terrain = &mut core.heightmap;
        for (x, z, distance) in brush_samples(terrain, center, radius) {
            let kind = core.terrain_brush_protection.at(x, z);
            if kind != 0 {
                protected |= i32::from(kind);
                continue;
            }
            free = true;
            let falloff = weight(distance, radius);
            if falloff == 0.0 {
                continue;
            }
            let current = terrain.get_height(x, z);
            let strength = amount * falloff;
            let next = match self.dab.mode {
                TerrainBrushMode::Raise => {
                    current + self.eased(current - self.original.get_height(x, z), strength)
                }
                TerrainBrushMode::Lower => {
                    current - self.eased(self.original.get_height(x, z) - current, strength)
                }
                mode => {
                    let target = match mode {
                        TerrainBrushMode::Flatten => self.dab.target,
                        TerrainBrushMode::Ramp => self.dab.ramp_height(terrain, x, z),
                        TerrainBrushMode::Smooth => self.original_average(terrain, x, z),
                        _ => unreachable!(),
                    };
                    let original = self.original.get_height(x, z);
                    let step = strength * (target - original).abs();
                    // Falloff weights the final displacement too. Otherwise a long hold
                    // saturates every interior sample and leaves a hard, lattice-shaped rim.
                    let covered_target = if falloff == 1.0 {
                        target
                    } else {
                        original + (target - original) * falloff
                    };
                    let delta = covered_target - current;
                    if delta * (target - original) <= 0.0 {
                        // Leaving a sample must not pull it back to a weaker dab's target.
                        current
                    } else if delta.abs() <= step {
                        covered_target
                    } else {
                        current + delta.signum() * step
                    }
                }
            };
            if next.to_bits() != current.to_bits() {
                terrain.set_source_sample(x, z, next);
                include(&mut changed, [x, z, x, z]);
            }
        }
        if let Some(rect) = changed {
            self.record_changes(terrain, rect);
        }
        let status = if !free && protected != 0 {
            protected | ALL_PROTECTED
        } else {
            0
        };
        (status, changed)
    }

    // The mean pre-stroke height within SMOOTH_REACH of the radius, at least the sample's
    // neighbours, so the brush smooths alike at every cell size (`TERRAIN-72`).
    fn original_average(&mut self, terrain: &TerrainSystem, x: usize, z: usize) -> f32 {
        let reach = (self.dab.radius * SMOOTH_REACH / terrain.cell_size_m())
            .round()
            .max(1.0);
        let r = reach as usize;
        let original = &self.original;
        *self.averages.entry((x, z)).or_insert_with(|| {
            let (mut sum, mut count) = (0.0, 0);
            for j in z.saturating_sub(r)..=(z + r).min(terrain.height - 1) {
                for i in x.saturating_sub(r)..=(x + r).min(terrain.width - 1) {
                    sum += original.get_height(i, j);
                    count += 1;
                }
            }
            sum / count as f32
        })
    }

    fn record_changes(&mut self, terrain: &mut TerrainSystem, rect: GridRect) {
        include(&mut self.bounds, rect);
        terrain.record_live_source_edit(rect);
        let [min_x, min_z, max_x, max_z] = world_bounds(terrain, rect);
        let margin = terrain.render_patch_border_margin_m();
        self.patch_scratch.clear();
        terrain.append_render_patch_keys_for_world_bounds(
            min_x - margin,
            min_z - margin,
            max_x + margin,
            max_z + margin,
            &mut self.patch_scratch,
        );
        for &key in &self.patch_scratch {
            self.visual_patches.insert(key);
            self.affected_patches
                .entry(key)
                .and_modify(|old| *old = union(*old, rect))
                .or_insert(rect);
        }
    }
}

impl TerrainDab {
    fn ramp_height(&self, terrain: &TerrainSystem, x: usize, z: usize) -> f32 {
        let (x, z) = terrain.grid_to_world_coords(x, z);
        let start = self.anchors.start_world;
        let ab = self.anchors.end_world - start;
        let t =
            ((Vector2::new(x, z) - start).dot(ab) / ab.length_squared().max(1.0)).clamp(0.0, 1.0);
        let a = self.anchors.start_height_m;
        let b = self.anchors.end_height_m;
        a + (b - a) * t
    }
}

fn world_bounds(terrain: &TerrainSystem, [x0, z0, x1, z1]: GridRect) -> [f32; 4] {
    let (min_x, min_z) = terrain.grid_to_world_coords(x0, z0);
    let (max_x, max_z) = terrain.grid_to_world_coords(x1, z1);
    [min_x, min_z, max_x, max_z]
}

fn brush_samples(
    terrain: &TerrainSystem,
    center: Vector2,
    radius: f32,
) -> impl Iterator<Item = (usize, usize, f32)> + use<> {
    // A source sample represents a cell-centred footprint. Include its half-cell fringe;
    // brush_weight weights a continuous coverage transition over one complete cell.
    let radius = radius + 0.5;
    let min_x = (center.x - radius).ceil().max(0.0) as usize;
    let min_z = (center.y - radius).ceil().max(0.0) as usize;
    let max_x = ((center.x + radius).floor() as usize).min(terrain.width - 1);
    let max_z = ((center.y + radius).floor() as usize).min(terrain.height - 1);
    (min_z..=max_z).flat_map(move |z| {
        (min_x..=max_x).filter_map(move |x| {
            let distance_sq = center.distance_squared_to(Vector2::new(x as f32, z as f32));
            (distance_sq < radius * radius).then(|| (x, z, distance_sq.sqrt()))
        })
    })
}

// Cell-space radial coverage, C1 at both ends of the one-cell boundary band. The cosine
// meets zero at the outside of that band; the centre keeps exactly its old strength.
fn brush_weight(distance: f32, radius: f32) -> f32 {
    let coverage = (radius + 0.5 - distance).clamp(0.0, 1.0);
    let coverage = coverage * coverage * (3.0 - 2.0 * coverage);
    coverage * (0.5 + 0.5 * (distance / (radius + 0.5) * std::f32::consts::PI).cos())
}

// The target modes' weight: exactly 1 inside the inner disc, then a C2 shoulder (smootherstep)
// that meets zero at the outside of the coverage band, at least one cell wide so a small brush
// keeps a soft rim. Raise and Lower keep the bell (`brush_weight`). The polynomial runs in f64:
// near its flat ends f32 rounding alone made it step up as the distance grew.
fn target_weight(distance: f32, radius: f32) -> f32 {
    let outer = f64::from(radius) + 0.5;
    let width = (outer * f64::from(1.0 - TARGET_INNER_SHARE)).clamp(1.0_f64.min(outer), outer);
    let t = ((outer - f64::from(distance)) / width).clamp(0.0, 1.0);
    (t * t * t * (t * (6.0 * t - 15.0) + 10.0)) as f32
}

impl SimCore {
    fn game_terrain_brush_grid(&self, pos: Vector2, radius: f32) -> Option<(Vector2, f32)> {
        let (half_x, half_z) = self.heightmap.half_world_extents();
        if !pos.is_finite()
            || pos.x.abs() > half_x
            || pos.y.abs() > half_z
            || !(10.0..=100.0).contains(&radius)
        {
            return None;
        }
        let (x, z) = self.heightmap.world_to_grid_coords(pos.x, pos.y);
        Some((Vector2::new(x, z), radius / self.heightmap.cell_size_m()))
    }

    /// Computes protected kinds in the coverage footprint and whether any sample is free.
    pub(crate) fn game_terrain_brush_status(
        &mut self,
        pos: Vector2,
        radius: f32,
        include_water: bool,
    ) -> i32 {
        let Some((center, radius)) = self.game_terrain_brush_grid(pos, radius) else {
            return OUTSIDE;
        };
        self.update_game_terrain_protection(center, radius + 0.5);
        let mut status = 0;
        let mut free = false;
        let mut wet = false;
        for (x, z, _) in brush_samples(&self.heightmap, center, radius) {
            let kind = self.terrain_brush_protection.at(x, z);
            status |= i32::from(kind);
            free |= kind == 0;
            if include_water && !wet {
                let (wx, wz) = self.heightmap.grid_to_world_coords(x, z);
                wet = self.watermap.visible_depth_world(wx, wz) > 0.001;
            }
        }
        if status != 0 && !free {
            status | ALL_PROTECTED
        } else if status == 0 && wet {
            WATER
        } else {
            status
        }
    }

    fn update_game_terrain_protection(&mut self, center: Vector2, radius: f32) {
        let reach = radius.ceil() as i32;
        let anchor = [center.x.floor() as i32, center.y.floor() as i32];
        let side = (2 * reach + 2) as usize;
        let revisions = [
            self.world_epoch,
            self.transit_network.roadbed.generation(),
            self.road_terrain_inputs.site_revision(),
            self.agriculture.visual_revision(),
            self.get_coal_pit_overlay_revision_internal(),
            u64::from(self.game_terrain_roads_follow),
        ];
        let key = (anchor, side, revisions);
        if self.terrain_brush_protection.key == Some(key) {
            return;
        }
        let mut mask = std::mem::take(&mut self.terrain_brush_protection);
        mask.key = Some(key);
        mask.origin = [anchor[0] - reach, anchor[1] - reach];
        mask.side = side;
        mask.revision = mask.revision.wrapping_add(1);
        mask.samples.resize(side * side, 0);
        mask.samples.fill(0);
        let margin = self.heightmap.cell_size_m();
        let (half_x, half_z) = self.heightmap.half_world_extents();
        let origin = Vector2::new(
            mask.origin[0] as f32 * margin - half_x,
            mask.origin[1] as f32 * margin - half_z,
        );
        let padding = Vector2::new(margin, margin);
        let broad =
            self.protection_in_rect(origin - padding, origin + padding * side as f32, u8::MAX);
        if broad != 0 {
            for (k, sample) in mask.samples.iter_mut().enumerate() {
                let at = origin + Vector2::new((k % side) as f32, (k / side) as f32) * margin;
                if at.x.abs() <= half_x && at.y.abs() <= half_z {
                    *sample = self.protection_at(at, padding, broad);
                }
            }
        }
        self.terrain_brush_protection = mask;
    }

    // Kinds whose footprint meets `[min, max]`: the window's broad test, before the samples.
    fn protection_in_rect(&self, min: Vector2, max: Vector2, candidates: u8) -> u8 {
        let rect = [min.x, min.y, max.x, max.y].map(f64::from);
        let mut status = 0;
        if candidates & ROAD != 0 && self.held_road_bed_meets(rect, |_| Some(None)) {
            status |= ROAD;
        }
        if candidates & BUILDING != 0 && self.allocator.any_site_hold_in_bounds(rect) {
            status |= BUILDING;
        }
        if candidates & FIELD != 0 && self.work_area_in_rect(min, max) {
            status |= FIELD;
        }
        status
    }

    // A sample is reserved when its own point lies on a grounded road bed's top or in a
    // building's flat pad (`TERRAIN-74`, the user's decision of 2026-11-28), or when its
    // interpolation cell (`at ± padding`, one sample of margin) meets a bridge or tunnel bed or
    // a work area. The graded terrain draws a grounded road and a pad from their own heights, not
    // the base (`Class::Road`, `Class::Pad`), and ties the ground beside them in at their seams,
    // so the free sample next to one reshapes the yard and leaves the pad, its support height and
    // the street unchanged. Under a bridge's deck and over a tunnel's bed the drawn ground is the
    // base itself, so its whole interpolation cell stays reserved there, or a reshaped neighbour
    // would pull the ground through the structure. Before, grounded roads and pads kept that
    // margin too: at 8 m cells it reserved a 20 m lot. O(candidate pieces and sites at the
    // sample).
    fn protection_at(&self, at: Vector2, padding: Vector2, candidates: u8) -> u8 {
        let (x, z) = (f64::from(at.x), f64::from(at.y));
        let cell = [at - padding, at + padding].map(|p| [p.x, p.y].map(f64::from));
        let cell = [cell[0][0], cell[0][1], cell[1][0], cell[1][1]];
        let mut status = 0;
        if candidates & ROAD != 0
            && (self.held_road_bed_meets([x, z, x, z], |grounded| grounded.then_some(Some((x, z))))
                || self.held_road_bed_meets(cell, |grounded| (!grounded).then_some(None)))
        {
            status |= ROAD;
        }
        // With "Roads follow" on, a pad whose front road follows the ground is free: release
        // re-seats its building on the moved street (`TERRAIN-75`).
        let follow = self.game_terrain_roads_follow;
        if candidates & BUILDING != 0
            && self
                .allocator
                .any_site_hold_at_where(at, |idx| !follow || !self.front_road_follows(idx))
        {
            status |= BUILDING;
        }
        if candidates & FIELD != 0 && self.work_area_in_rect(at - padding, at + padding) {
            status |= FIELD;
        }
        status
    }

    // Whether building `idx`'s front road follows the ground at release (`edge_follows_ground`).
    // O(1).
    fn front_road_follows(&self, idx: usize) -> bool {
        self.allocator.buildings.get(idx).is_some_and(|building| {
            building.edge_idx < self.region_graph.edge_count()
                && self.region_graph.edge_follows_ground(building.edge_idx)
        })
    }

    fn work_area_in_rect(&self, min: Vector2, max: Vector2) -> bool {
        let corners = [
            min,
            Vector2::new(max.x, min.y),
            max,
            Vector2::new(min.x, max.y),
        ];
        self.allocator.field_clearance.overlaps_polygon(&corners)
            || self
                .allocator
                .extraction_clearance
                .overlaps_polygon(&corners)
    }

    // Whether a road bed the ground must not move has a top triangle in `rect`: every bed, or
    // with "Roads follow" on only the beds that will not follow the ground at release
    // (`TERRAIN-68`): bridge and tunnel spans and the nodes that hold their height, the pieces
    // `follow_local_ground_change` leaves where they are. `test` takes whether the piece is a
    // grounded one (it follows the ground when allowed to) and answers `None` to skip the piece,
    // `Some(None)` to take a triangle meeting the rectangle, or `Some(Some(point))` to take a
    // triangle holding that point. O(pieces in rect x their triangles in rect).
    fn held_road_bed_meets(
        &self,
        rect: [f64; 4],
        test: impl Fn(bool) -> Option<Option<(f64, f64)>>,
    ) -> bool {
        use crate::simulation::network::roadbed::{CoverageTriangle, PieceId};
        let graph = &self.region_graph;
        let follow = self.game_terrain_roads_follow;
        // The piece being visited's answer, from `keep` to the triangles' test.
        let wanted = std::cell::Cell::new(None);
        self.transit_network.roadbed.any_top_triangle_points_of_pieces_in_bounds(
            rect,
            |piece| {
                let grounded = match piece {
                    PieceId::Span(edge) => graph.edge_follows_ground(edge),
                    PieceId::Node(node) => graph.node_follows_ground(node),
                };
                wanted.set(test(grounded));
                (!follow || !grounded) && wanted.get().is_some()
            },
            |triangle| match wanted.get().flatten() {
                Some((x, z)) => CoverageTriangle::new(&triangle).is_some_and(|t| t.holds(x, z)),
                None => {
                    let mut intersects = false;
                    clip_triangle_to_rect(triangle, rect, |_| intersects = true);
                    intersects
                }
            },
        )
    }

    /// Flatten's target under `pos`, in metres: a building's floor height on its pad or paved
    /// yard, so one stroke levels the yard flush with the building, else the source height.
    pub(crate) fn game_terrain_flatten_height_m(&self, pos: Vector2) -> f32 {
        self.allocator
            .site_support_height_at(pos)
            .unwrap_or_else(|| self.get_height_at_internal(pos))
    }

    /// Starts a gameplay stroke, freezing the settings and initial flatten height.
    pub(crate) fn begin_game_terrain_stroke(
        &mut self,
        mode: TerrainBrushMode,
        pos: Vector2,
        radius: f32,
        strength: f32,
        anchor_a: Vector3,
        anchor_b: Vector3,
    ) {
        if self.game_terrain_brush_grid(pos, radius).is_none()
            || self.terrain_stroke_active
            || ![0.0, 1.0, 2.0].contains(&strength)
            || !anchor_a.is_finite()
            || !anchor_b.is_finite()
        {
            return;
        }
        self.start_terrain_stroke_internal();
        // Asynchronous render readers retain the committed surface while the live textures
        // are installed directly. They only receive a new payload revision at release. The
        // stroke reads its pre-stroke heights from the same copy.
        let original = self.shared_terrain_copy();
        let index = strength as usize;
        let speed = match mode {
            TerrainBrushMode::Raise | TerrainBrushMode::Lower => {
                (RAISE_PER_DIAMETER[index] * radius * 2.0).min(MAX_RAISE_M_S)
            }
            _ => TARGET_SECONDS[index].recip(),
        };
        self.game_terrain_stroke = Some(GameTerrainStroke {
            dab: TerrainDab {
                mode,
                radius,
                speed,
                target: self.game_terrain_flatten_height_m(pos),
                anchors: SlopeAnchors {
                    start_world: Vector2::new(anchor_a.x, anchor_a.z),
                    start_height_m: anchor_a.y,
                    end_world: Vector2::new(anchor_b.x, anchor_b.z),
                    end_height_m: anchor_b.y,
                },
            },
            roads_follow: self.game_terrain_roads_follow,
            cursor: pos,
            published_source_generation: self.heightmap.source_generation(),
            original,
            bounds: None,
            patch_scratch: Vec::with_capacity(4),
            visual_patches: HashSet::with_capacity(4),
            affected_patches: HashMap::with_capacity(4),
            change: Vec::new(),
            averages: HashMap::new(),
            settling: Vec::new(),
        });
    }

    /// Integrates the elapsed pointer segment and writes its changes during the current frame.
    /// O(dabs × brush samples), plus local indexed protection when the mask moves.
    pub(crate) fn game_terrain_stroke_step(&mut self, pos: Vector2, elapsed: f64) -> i32 {
        if !elapsed.is_finite() || elapsed <= 0.0 || !pos.is_finite() {
            return 0;
        }
        let Some(mut stroke) = self.game_terrain_stroke.take() else {
            return 0;
        };
        self.adopt_book_and_seal_take();
        let status = stroke.sweep(self, pos, elapsed);
        self.game_terrain_stroke = Some(stroke);
        status
    }

    /// Visits the render patches that need new live heights since the last refresh, with their
    /// live source heights. O(the patches' samples) per patch.
    pub(crate) fn visit_game_terrain_visual_patches(
        &mut self,
        mut visit: impl FnMut(PatchKey, crate::simulation::terrain::TerrainPatchSnapshot),
    ) -> bool {
        let Some(stroke) = &mut self.game_terrain_stroke else {
            return false;
        };
        let changed = !stroke.visual_patches.is_empty();
        for key in stroke.visual_patches.drain() {
            if let Some(patch) = self.heightmap.source_patch_snapshot(key.0, key.1) {
                visit(key, patch);
            }
        }
        changed
    }

    /// The open stroke's live change ([`TerrainStrokeChange`]), or `None` before it changed a
    /// sample. The renderer draws a graded cell during a stroke as the live base plus its
    /// pre-stroke graded delta, so without it a pad vertex read the live change of its free
    /// neighbours and the pad moved (a probe: by up to 6.8 m after a one-second Strong 40 m Raise
    /// beside a 20 m lot); with it the pad's vertices take their pre-stroke base and the yard's
    /// items follow the live ground. O(the changed rectangle's samples), into the stroke's own
    /// buffer.
    pub(crate) fn game_terrain_stroke_change(&mut self) -> Option<TerrainStrokeChange<'_>> {
        let stroke = self.game_terrain_stroke.as_mut()?;
        let [x0, z0, x1, z1] = stroke.bounds?;
        let terrain = &self.heightmap;
        let [x0, z0] = [x0.saturating_sub(1), z0.saturating_sub(1)];
        let [x1, z1] = [(x1 + 1).min(terrain.width - 1), (z1 + 1).min(terrain.height - 1)];
        let original = &stroke.original;
        stroke.change.clear();
        stroke.change.extend((z0..=z1).flat_map(|z| {
            (x0..=x1).map(move |x| terrain.get_height(x, z) - original.get_height(x, z))
        }));
        let (x, z) = terrain.grid_to_world_coords(x0, z0);
        Some(TerrainStrokeChange {
            origin: [x, z],
            cell_m: terrain.cell_size_m(),
            size: [x1 - x0 + 1, z1 - z0 + 1],
            samples: &stroke.change,
        })
    }

    /// Closes a stroke and rebuilds the dependent terrain without regrading the graph.
    pub(crate) fn finish_game_terrain_stroke(&mut self) -> bool {
        let Some(stroke) = self.game_terrain_stroke.take() else {
            return false;
        };
        self.terrain_stroke_active = false;
        let Some(bounds @ [x0, z0, x1, z1]) = stroke.bounds else {
            return false;
        };
        let mut before = Vec::with_capacity((x1 - x0 + 1) * (z1 - z0 + 1));
        let mut after = Vec::with_capacity(before.capacity());
        for z in z0..=z1 {
            for x in x0..=x1 {
                before.push(stroke.original.get_height(x, z));
                after.push(self.heightmap.get_height(x, z));
            }
        }
        let heights = TerrainStrokeHeights {
            bounds,
            before: before.into(),
            after: after.into(),
            roads_follow: stroke.roads_follow,
        };

        let mut patches: Vec<_> = stroke.affected_patches.into_iter().collect();
        patches.sort_unstable_by_key(|&(key, _)| key);
        for (key, rect) in patches {
            let [x0, z0, x1, z1] = world_bounds(&self.heightmap, rect);
            let margin = self.heightmap.render_patch_border_margin_m();
            let Some((a, b, c, d)) = self.heightmap.render_patch_world_bounds(key.0, key.1) else {
                continue;
            };
            self.mark_terrain_authoring_payload_bounds([
                (x0 - margin).max(a),
                (z0 - margin).max(b),
                (x1 + margin).min(c),
                (z1 + margin).min(d),
            ]);
        }
        // An undone stroke's restore rebuilds its own dependents.
        if self.record_game_terrain_stroke(Box::new(heights)) {
            self.finish_game_terrain_dependents(bounds);
        }
        // The yards over the changed ground (round YD2, marked by the payload bounds' base
        // record), or over the ground a refused stroke's undo restored.
        self.publish_pending_yards();
        true
    }

    /// Pushes a stroke's history, moving the roads with the ground first when the stroke had
    /// "Roads follow" on, and then re-seating the buildings on the moved roads
    /// (`TERRAIN-75`): the roads' undo record, the buildings' and the terrain's form one group,
    /// the terrain's on top, so undo restores all three and redo finds the stroke. A move that
    /// leaves a road steeper than the 1:3 maximum, a junction without a layout or a building
    /// hanging over or under its street (`TERRAIN-94`) undoes the whole stroke and leaves its
    /// reason in `game_terrain_rejection`. Returns whether the stroke stands.
    pub(in crate::nodes::sim) fn record_game_terrain_stroke(
        &mut self,
        heights: Box<TerrainStrokeHeights>,
    ) -> bool {
        let group = self.next_undo_group();
        self.undo_batch_group = Some(group);
        let rejection = if heights.roads_follow {
            self.follow_roads_to_game_terrain(&heights)
                .and_then(|edges| self.reseat_buildings_on_followed_roads(&edges))
                .err()
        } else {
            None
        };
        self.push_undo_snapshot(Self::terrain_history_record(heights));
        self.undo_batch_group = None;
        let Some(reason) = rejection else {
            return true;
        };
        crate::debug_log!("terrain", "gameplay stroke undone: {}", reason);
        self.game_terrain_rejection = Some(reason);
        self.undo_action_in_pool();
        false
    }

    // Moves the standard roads under a stroke with the ground (`follow_local_ground_change`),
    // walkways among them: a footpath is a standard edge, held to the same 1:3 limit,
    // and rebuilds what stands on them locally, as the border connection's in-place edit does
    // (`ROAD-122`): the graph's undo record first, then the routing graph, lots, roadbed,
    // render chunks, lanes with their agents, and the doors. Returns the moved roads, or the
    // reason to undo the stroke. O(roads under the stroke and their lane closure), independent
    // of the city.
    fn follow_roads_to_game_terrain(
        &mut self,
        heights: &TerrainStrokeHeights,
    ) -> Result<HashSet<usize>, &'static str> {
        let cell = self.heightmap.cell_size_m();
        let [x0, z0, x1, z1] = world_bounds(&self.heightmap, heights.bounds);
        // Bilinear reads reach one cell past the changed samples.
        let (min, max) = (
            Vector3::new(x0 - cell, 0.0, z0 - cell),
            Vector3::new(x1 + cell, 0.0, z1 + cell),
        );
        let mut candidates = Vec::new();
        self.region_graph
            .visit_edges_near_aabb(min, max, |edge| candidates.push(edge));
        candidates.sort_unstable();
        candidates.dedup();
        if candidates.is_empty() {
            return Ok(HashSet::new());
        }
        let roads: HashSet<usize> = candidates.iter().copied().collect();
        let grades_before: HashMap<usize, f32> = candidates
            .iter()
            .map(|&edge| {
                (
                    edge,
                    crate::nodes::sim::core::edge_grade(&self.region_graph, edge),
                )
            })
            .collect();
        let checkpoint = self
            .region_graph
            .capture_undo_for_local_topology(roads, HashSet::new());
        let (mut edges, mut nodes) = (HashSet::new(), HashSet::new());
        let terrain = &self.heightmap;
        self.region_graph.follow_local_ground_change(
            terrain,
            &candidates,
            |x, z| heights.delta_m(terrain, x, z),
            &mut edges,
            &mut nodes,
        );
        if edges.is_empty() {
            return Ok(edges);
        }
        self.push_undo_snapshot(crate::nodes::sim::core::SimulationSnapshot {
            roadbed: None,
            graded: None,
            terrain: None,
            water: None,
            trans_graph: Some(checkpoint),
            runtime: None,
            group: 0,
            charged: 0.0,
            taken: Default::default(),
        });
        self.schedule_cch_rebuild_of_live_graph();
        self.transit_network
            .mark_surface_dirty_from_sets(&edges, &nodes);
        self.mark_local_network_render_dirty();
        // Godot's main thread runs the release; the lane passes are parallel (CODE-17).
        crate::thread_pools::install(|| self.rebuild_in_place_edit_locally(&edges, &nodes));
        self.transit_network
            .roadbed
            .compile_dirty(&self.region_graph);
        if !self.transit_network.roadbed.failed_nodes().is_empty() {
            return Err("A junction can't follow this ground");
        }
        match crate::nodes::sim::core::steepened_profile(&self.region_graph, &edges, &grades_before)
        {
            Some(_) => Err("A road or path would be steeper than 1:3"),
            None => Ok(edges),
        }
    }

    // Re-seats the buildings fronting the roads a stroke moved (`TERRAIN-75`, decision D1 (b)):
    // each takes the height placement chooses on the moved road and the new ground, as one
    // group (`reseat_support_heights`); one with no allowed height keeps its own while it joins
    // its street, and takes a drive of up to 1:2 where it would hang; where none seats it, the
    // reason to undo the stroke, with no building changed (`TERRAIN-94`). Their
    // old heights go on the stroke's undo group. O(buildings fronting the moved roads × one
    // support solve, and one more for each that would hang) through the 512 m chunks, independent of the city.
    // Then the ramps of every site near the moved roads' pieces resolve again (`TERRAIN-92`), a
    // house that kept its height among them: its street moved under its ramps. The same step as
    // the roadbed publication's (`resolve_site_ramps_near` over the pieces it will take), so
    // that publication finds them fresh; O(sites within the ramp reach of the moved pieces ×
    // one ramp resolve) through the 64 m site cells, following the roads the release moved.
    fn reseat_buildings_on_followed_roads(
        &mut self,
        edges: &HashSet<usize>,
    ) -> Result<(), &'static str> {
        if edges.is_empty() {
            return Ok(());
        }
        let cell_m = self.config.zone_cell_m;
        let candidates =
            self.allocator
                .buildings_fronting("re-seat", &self.region_graph, edges, edges, cell_m);
        let old = if candidates.is_empty() {
            Vec::new()
        } else {
            let environment = crate::simulation::buildings::allocator::BuildingSiteEnvironment {
                road_surface: &self.transit_network.roadbed,
                terrain: &self.heightmap,
                parcels: None,
            };
            self.allocator
                .reseat_support_heights(&candidates, cell_m, &self.region_graph, environment)
                .ok_or("A building can't follow this ground")?
        };
        let roadbed = &self.transit_network.roadbed;
        let ramps = self.allocator.resolve_site_ramps_near(
            roadbed.pending_terrain_piece_bounds().iter().copied(),
            roadbed,
        );
        if old.is_empty() && ramps == 0 {
            return Ok(());
        }
        self.publish_pending_building_site_changes();
        if !old.is_empty() {
            self.push_building_support_undo(old);
        }
        Ok(())
    }

    // The buildings' old support heights as one undo record, by stable handle: the simulation
    // runs between release and undo, and a removal renumbers buildings. O(re-seated buildings).
    fn push_building_support_undo(&mut self, old: Vec<(usize, f32)>) {
        let allocator = &mut self.allocator;
        allocator
            .building_handles
            .register_appended(allocator.buildings.len());
        let supports = old
            .into_iter()
            .map(|(idx, height)| (allocator.building_handles.handle(idx), height))
            .collect();
        self.push_undo_snapshot(crate::nodes::sim::core::SimulationSnapshot {
            roadbed: None,
            graded: None,
            terrain: None,
            water: None,
            trans_graph: None,
            runtime: Some(
                crate::nodes::sim::core::SimulationRuntimeSnapshot::BuildingSupports(supports),
            ),
            group: 0,
            charged: 0.0,
            taken: Default::default(),
        });
    }

    /// Restores the support heights a re-seat recorded (`TERRAIN-75`), bit for bit; a building
    /// removed since is skipped. O(recorded buildings).
    pub(in crate::nodes::sim) fn restore_building_supports(
        &mut self,
        supports: &[(BuildingHandle, f32)],
    ) {
        let heights: Vec<(usize, f32)> = supports
            .iter()
            .filter_map(|&(handle, height)| {
                Some((self.allocator.building_handles.resolve(handle)?, height))
            })
            .collect();
        if heights.is_empty() {
            return;
        }
        self.allocator
            .set_support_heights(&heights, self.config.zone_cell_m);
        self.publish_pending_building_site_changes();
    }

    /// Restores the rectangle captured by gameplay terrain history.
    pub(in crate::nodes::sim) fn restore_game_terrain_heights(
        &mut self,
        heights: &TerrainStrokeHeights,
    ) {
        let [x0, z0, x1, _] = heights.bounds;
        let width = x1 - x0 + 1;
        for (j, row) in heights.before.chunks_exact(width).enumerate() {
            for (i, &height) in row.iter().enumerate() {
                let (x, z) = (x0 + i, z0 + j);
                if height.to_bits() != heights.after[j * width + i].to_bits() {
                    self.heightmap.set_source_sample(x, z, height);
                }
            }
        }
        self.heightmap.record_live_source_edit(heights.bounds);
        let [x0, z0, x1, z1] = world_bounds(&self.heightmap, heights.bounds);
        let margin = self.heightmap.render_patch_border_margin_m();
        self.mark_terrain_authoring_payload_bounds([
            x0 - margin,
            z0 - margin,
            x1 + margin,
            z1 + margin,
        ]);
        self.finish_game_terrain_dependents(heights.bounds);
    }

    // `bounds`: the source samples the stroke or its restore changed.
    fn finish_game_terrain_dependents(&mut self, bounds: GridRect) {
        // The editor re-grades the whole RegionGraph with sync_to_terrain. Gameplay keeps the
        // source under road beds unless "Roads follow" moved the roads locally at release, and
        // that move placed their doors itself (`place_doors_on_lifted_lanes`). Entrances read
        // no terrain, so the stroke rebuilds none (`TERRAIN-67`).
        // The authored water follows the changed ground in place (`TERRAIN-37`/`38`).
        let water_before = self.watermap.baseline_depth_snapshot();
        self.refresh_authored_water_after_terrain_change();
        self.rebuild_bedrock_after_terrain(bounds, &water_before);
    }

    // The exposed bedrock (`VEG-48`) around the changed ground, and around every water chunk
    // whose depths moved: a lake level the stroke changed can reach far past it. O(the stroke's
    // rectangle and each moved water chunk, grown by the exposure's reach).
    fn rebuild_bedrock_after_terrain(
        &mut self,
        [x0, z0, x1, z1]: GridRect,
        water_before: &SparseChunkGrid<f32>,
    ) {
        let mut changed = self.rebuild_bedrock_over((x0, x1), (z0, z1));
        let water = self.watermap.baseline_depth_grid();
        let mut chunks = Vec::new();
        water.diverged_chunks_since(water_before, &mut chunks);
        chunks.sort_unstable();
        let size = water.chunk_size();
        let (width, height) = self.biome_map.grid_dimensions();
        for (cx, cz) in chunks {
            let (a, b) = (cx * size, cz * size);
            if a < width && b < height {
                let xs = (a, (a + size - 1).min(width - 1));
                let zs = (b, (b + size - 1).min(height - 1));
                changed |= self.rebuild_bedrock_over(xs, zs);
            }
        }
        if changed {
            Arc::make_mut(&mut self.biome_map).advance_revision();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::core::config::WorldConfig;

    fn brush_core(cell_m: f32) -> SimCore {
        SimCore::new(WorldConfig::new(640.0, 640.0, 10.0, 10.0).with_terrain_resolution(cell_m))
    }

    #[test]
    fn gameplay_terrain_coverage_is_continuous_and_compact() {
        for kernel in [brush_weight, target_weight] {
            for radius in [1.0, 4.0, 50.0] {
                assert_eq!(kernel(0.0, radius).to_bits(), 1.0_f32.to_bits());
                let mut previous = 1.0;
                for step in 1..=1000 {
                    let d = (radius + 0.5) * step as f32 / 1000.0;
                    let weight = kernel(d, radius);
                    assert!((0.0..=previous).contains(&weight));
                    assert!(previous - weight < 0.005);
                    previous = weight;
                }
                assert_eq!(previous, 0.0);
                assert!(kernel(radius, radius) > 0.0);
                assert_eq!(kernel(radius + 0.6, radius), 0.0);
            }
        }
        // The target modes' inner disc takes full weight (`TERRAIN-67` D1).
        for radius in [4.0, 50.0] {
            let inner = (radius + 0.5) * TARGET_INNER_SHARE;
            assert_eq!(target_weight(inner, radius).to_bits(), 1.0_f32.to_bits());
            assert!(target_weight(inner + 0.1, radius) < 1.0);
        }
    }

    // A held Flatten on a 10 % slope levels the whole inner disc to the height at press, at
    // 8 m and 2 m cells (`TERRAIN-67` D1): the bell reached the target only at the centre.
    #[test]
    fn gameplay_flatten_levels_the_inner_disc_on_a_slope() {
        for cell_m in [8.0, 2.0] {
            let mut core = brush_core(cell_m);
            for z in 0..core.heightmap.height {
                for x in 0..core.heightmap.width {
                    let (wx, _) = core.heightmap.grid_to_world_coords(x, z);
                    core.heightmap.set_height(x, z, 0.1 * wx);
                }
            }
            let at = Vector2::new(13.0, -7.0);
            let radius = 50.0;
            let target = core.game_terrain_flatten_height_m(at);
            core.begin_game_terrain_stroke(
                TerrainBrushMode::Flatten,
                at,
                radius,
                1.0,
                Vector3::ZERO,
                Vector3::ZERO,
            );
            for _ in 0..60 {
                assert_eq!(core.game_terrain_stroke_step(at, 1.0 / 60.0), 0);
            }
            assert!(core.finish_game_terrain_stroke());
            let inner = (radius + 0.5 * cell_m) * TARGET_INNER_SHARE;
            let mut levelled = 0;
            for z in 0..core.heightmap.height {
                for x in 0..core.heightmap.width {
                    let (wx, wz) = core.heightmap.grid_to_world_coords(x, z);
                    if Vector2::new(wx, wz).distance_to(at) <= inner {
                        let height = core.heightmap.get_height(x, z);
                        assert!(
                            (height - target).abs() < 0.01,
                            "cell {cell_m} m: {height} at {wx},{wz} against {target}"
                        );
                        levelled += 1;
                    }
                }
            }
            assert!(levelled > 20);
            // The ground just outside the brush is the slope it was, but for the shoulder's foot
            // running out softly (`TERRAIN-108`).
            let (rim_x, rim_z) = core.heightmap.world_to_grid_coords(at.x + radius + cell_m, at.y);
            let rim = core.heightmap.get_height(rim_x.round() as usize, rim_z.round() as usize);
            let (rx, _) = core
                .heightmap
                .grid_to_world_coords(rim_x.round() as usize, rim_z.round() as usize);
            assert!((rim - 0.1 * rx).abs() < 0.1, "{rim} at {rx}");
        }
    }

    #[test]
    fn gameplay_terrain_covered_edges_keep_centre_support_and_bitwise_history() {
        for cell_m in [8.0, 2.0] {
            for mode in [
                TerrainBrushMode::Raise,
                TerrainBrushMode::Lower,
                TerrainBrushMode::Ramp,
            ] {
                let mut core = brush_core(cell_m);
                let before = core.heightmap.clone_source_dense();
                let at = Vector2::ZERO;
                let radius = 40.0;
                core.begin_game_terrain_stroke(
                    mode,
                    at,
                    radius,
                    1.0,
                    Vector3::new(-40.0, 1.0, 0.0),
                    Vector3::new(40.0, 3.0, 0.0),
                );
                core.game_terrain_stroke_step(at, 1.5);
                let centre = core.get_height_at_internal(at);
                let expected = match mode {
                    TerrainBrushMode::Raise => 12.0,
                    TerrainBrushMode::Lower => -12.0,
                    _ => 2.0,
                };
                assert!((centre - expected).abs() < 0.001);
                let (gx, gz) = core.heightmap.world_to_grid_coords(0.0, 0.0);
                // The old strict centre-in-disc test left this sample completely unchanged.
                let edge_x = gx as usize + (radius / cell_m) as usize;
                let edge = core.heightmap.get_height(edge_x, gz as usize).abs();
                // The bell's rim keeps under 5 % of the centre's change; the target modes'
                // shoulder (`TERRAIN-67` D1) is wider at 8 m cells: 0.24 m of a 3 m ramp end.
                let rim_share = if matches!(mode, TerrainBrushMode::Ramp) { 0.15 } else { 0.05 };
                assert!(edge > 0.0 && edge < centre.abs() * rim_share);
                for z in 0..core.heightmap.height {
                    for x in 0..core.heightmap.width {
                        let (wx, wz) = core.heightmap.grid_to_world_coords(x, z);
                        if Vector2::new(wx, wz).length() >= radius + cell_m * 0.5 {
                            let k = z * core.heightmap.width + x;
                            assert_eq!(
                                core.heightmap.get_height(x, z).to_bits(),
                                before[k].to_bits()
                            );
                        }
                    }
                }
                // Another long hold cannot erase a ramp's lateral falloff.
                if matches!(mode, TerrainBrushMode::Ramp) {
                    core.game_terrain_stroke_step(at, 3.0);
                    assert_eq!(
                        core.heightmap
                            .get_height(edge_x, gz as usize)
                            .abs()
                            .to_bits(),
                        edge.to_bits()
                    );
                    core.game_terrain_stroke_step(Vector2::new(30.0, 0.0), 1.0 / 240.0);
                    assert_eq!(core.get_height_at_internal(at).to_bits(), centre.to_bits());
                }
                assert!(core.finish_game_terrain_stroke());
                let after = core.heightmap.clone_source_dense();
                assert!(core.undo_action_internal());
                assert!(
                    core.heightmap
                        .clone_source_dense()
                        .iter()
                        .zip(&before)
                        .all(|(a, b)| a.to_bits() == b.to_bits())
                );
                assert!(core.redo_terrain_action_internal());
                assert!(
                    core.heightmap
                        .clone_source_dense()
                        .iter()
                        .zip(&after)
                        .all(|(a, b)| a.to_bits() == b.to_bits())
                );
            }
        }
    }

    fn hold(core: &mut SimCore, mode: TerrainBrushMode, at: Vector2, radius: f32, seconds: f64) {
        core.begin_game_terrain_stroke(mode, at, radius, 2.0, Vector3::ZERO, Vector3::ZERO);
        for _ in 0..(seconds * 60.0) as usize {
            core.game_terrain_stroke_step(at, 1.0 / 60.0);
        }
        assert!(core.finish_game_terrain_stroke());
    }

    // The steepest step between two neighbours, rise over run.
    fn steepest(core: &SimCore) -> f32 {
        let map = &core.heightmap;
        let mut most: f32 = 0.0;
        for z in 0..map.height {
            for x in 0..map.width {
                let here = map.get_height(x, z);
                if x + 1 < map.width {
                    most = most.max((map.get_height(x + 1, z) - here).abs());
                }
                if z + 1 < map.height {
                    most = most.max((map.get_height(x, z + 1) - here).abs());
                }
            }
        }
        most / map.cell_size_m()
    }

    // `TERRAIN-108`: however long Strong is held, one press changes the ground by a share of the
    // brush's size and its sides stand no steeper than loose earth; a second press goes deeper
    // and wider; undo restores every bit the slump moved outside the brush.
    #[test]
    fn a_long_hold_ends_in_a_pit_with_slumped_sides() {
        for (cell_m, radii) in [(8.0, &[10.0, 100.0][..]), (2.0, &[30.0])] {
            for (mode, sign) in [
                (TerrainBrushMode::Raise, 1.0),
                (TerrainBrushMode::Lower, -1.0),
            ] {
                for &radius in radii {
                    let mut core = brush_core(cell_m);
                    let before = core.heightmap.clone_source_dense();
                    hold(&mut core, mode, Vector2::ZERO, radius, 12.0);
                    let most = MAX_CHANGE_PER_DIAMETER * radius * 2.0;
                    let once = core.get_height_at_internal(Vector2::ZERO) * sign;
                    assert!(once > most * 0.9 && once < most + 0.01, "{once} of {most}");
                    assert!(
                        steepest(&core) < slump::MAX_SLOPE + 0.01,
                        "{}",
                        steepest(&core)
                    );
                    hold(&mut core, mode, Vector2::ZERO, radius, 12.0);
                    let twice = core.get_height_at_internal(Vector2::ZERO) * sign;
                    assert!(twice > once * 1.5);
                    assert!(
                        steepest(&core) < slump::MAX_SLOPE + 0.01,
                        "{}",
                        steepest(&core)
                    );
                    assert!(core.undo_action_internal() && core.undo_action_internal());
                    let after = core.heightmap.clone_source_dense();
                    assert!(
                        after
                            .iter()
                            .zip(&before)
                            .all(|(a, b)| a.to_bits() == b.to_bits())
                    );
                }
            }
        }
    }

    // A cliff already in the ground stays: a stroke beside it moves only what it steepened.
    #[test]
    fn a_stroke_beside_a_cliff_leaves_the_cliff() {
        let mut core = brush_core(8.0);
        for z in 0..core.heightmap.height {
            for x in 0..core.heightmap.width {
                let (wx, _) = core.heightmap.grid_to_world_coords(x, z);
                core.heightmap
                    .set_height(x, z, if wx > 100.0 { 40.0 } else { 0.0 });
            }
        }
        let before = core.heightmap.clone_source_dense();
        hold(&mut core, TerrainBrushMode::Raise, Vector2::ZERO, 30.0, 1.0);
        for z in 0..core.heightmap.height {
            for x in 0..core.heightmap.width {
                let (wx, _) = core.heightmap.grid_to_world_coords(x, z);
                if wx > 90.0 {
                    let was = before[z * core.heightmap.width + x];
                    assert_eq!(core.heightmap.get_height(x, z).to_bits(), was.to_bits());
                }
            }
        }
        assert!(core.get_height_at_internal(Vector2::ZERO) > 10.0);
    }

    // Without "Roads follow" a stroke's release, undo and redo rebuild no entrance: entrances
    // read no terrain, and the city-wide rebuild cost O(buildings) per release (`TERRAIN-67`).
    #[test]
    fn gameplay_stroke_release_undo_and_redo_rebuild_no_entrance() {
        let mut core = brush_core(8.0);
        let entrances = core.allocator.entrance_ref_revision();
        core.begin_game_terrain_stroke(
            TerrainBrushMode::Raise,
            Vector2::ZERO,
            30.0,
            1.0,
            Vector3::ZERO,
            Vector3::ZERO,
        );
        core.game_terrain_stroke_step(Vector2::ZERO, 0.5);
        assert!(core.finish_game_terrain_stroke());
        assert_eq!(core.allocator.entrance_ref_revision(), entrances);
        assert!(core.undo_action_internal());
        assert_eq!(core.allocator.entrance_ref_revision(), entrances);
        assert!(core.redo_terrain_action_internal());
        assert_eq!(core.allocator.entrance_ref_revision(), entrances);
    }

    // The dab loop's allocations, for Heaptrack (`--record-only`, then `heaptrack_print` on the
    // stacks through `GameTerrainStroke::apply`): a 200 m Raise swept 400 m across ground the
    // stroke has not touched at 2 m cells, then (`touched`) swept back over it. Fresh ground may
    // allocate only once per storage chunk and height-revision region first written, and the
    // mask's buffer once; touched ground not at all.
    fn sweep_for_allocations(touched: bool) {
        let mut core = brush_core(2.0);
        core.begin_game_terrain_stroke(
            TerrainBrushMode::Raise,
            Vector2::new(-200.0, 0.0),
            100.0,
            1.0,
            Vector3::ZERO,
            Vector3::ZERO,
        );
        let mut stroke = core.game_terrain_stroke.take().unwrap();
        let path = |frame: usize| Vector2::new(-200.0 + frame as f32 * 4.0, 0.0);
        if touched {
            for frame in 0..=100 {
                stroke.apply(&mut core, path(frame), 0.01);
            }
        }
        for frame in 0..=100 {
            std::hint::black_box(stroke.apply(&mut core, path(frame), 0.01));
        }
    }

    #[test]
    #[ignore = "Heaptrack allocation probe; run alone under heaptrack --record-only"]
    fn gameplay_terrain_dab_allocations_fresh_ground() {
        sweep_for_allocations(false);
    }

    #[test]
    #[ignore = "Heaptrack allocation probe; run alone under heaptrack --record-only"]
    fn gameplay_terrain_dab_allocations_touched_ground() {
        sweep_for_allocations(true);
    }

    // Measures only midpoint-dab apply: source writes, local protection and dirty tracking.
    // Setup, begin, history finalisation, payload upload and dependency rebuilds are untimed.
    // Total integrated amount stays below 1, so both kernels keep writing in every round.
    #[test]
    #[ignore = "opt-in matched release apply measurement; run with --nocapture --test-threads=1"]
    fn gameplay_terrain_apply_timing() {
        use std::hint::black_box;
        use std::time::Instant;

        for cell_m in [8.0, 2.0] {
            for mode in [TerrainBrushMode::Raise, TerrainBrushMode::Ramp] {
                let mut core = brush_core(cell_m);
                core.begin_game_terrain_stroke(
                    mode,
                    Vector2::ZERO,
                    100.0,
                    1.0,
                    Vector3::new(-100.0, 20.0, 0.0),
                    Vector3::new(100.0, 0.0, 0.0),
                );
                let mut stroke = core.game_terrain_stroke.take().unwrap();
                for _ in 0..240 {
                    black_box(stroke.apply(&mut core, Vector2::ZERO, 0.000001));
                }
                let mut rounds = Vec::new();
                for _ in 0..9 {
                    let start = Instant::now();
                    for _ in 0..2400 {
                        black_box(stroke.apply(&mut core, Vector2::ZERO, black_box(0.000001)));
                    }
                    rounds.push(start.elapsed().as_secs_f64() * 1e6 / 2400.0);
                }
                rounds.sort_by(f64::total_cmp);
                eprintln!(
                    "terrain apply cell={cell_m}m mode={} radius=100m median={:.3}us range={:.3}..{:.3}us",
                    if matches!(mode, TerrainBrushMode::Raise) {
                        "raise"
                    } else {
                        "ramp"
                    },
                    rounds[4],
                    rounds[0],
                    rounds[8]
                );
            }
        }
    }
}

