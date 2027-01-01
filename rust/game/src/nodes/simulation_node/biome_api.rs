// SPDX-License-Identifier: GPL-3.0-or-later

//! Biome map queries for the renderer, debug views and probes, and the biome brush (`VEG-53`).

pub(super) mod floor;

use super::*;
use crate::nodes::sim::editing::MAX_BIOME_BRUSH_RADIUS_M;
use crate::simulation::biome::BiomeMap;
use std::sync::Arc;

#[godot_api(secondary)]
impl SimulationNode {
    /// Returns the biome at a world point: `primary` and `secondary` (class ids), their names
    /// `primary_name` and `secondary_name`, and `blend`, the secondary's share (0 to 0.5).
    #[func]
    pub fn get_biome_at(&self, world_x: f32, world_z: f32) -> VarDictionary {
        let map = self.biome_map();
        let sample = map.biome_at(world_x, world_z);
        let mut out = VarDictionary::new();
        out.set("primary", sample.primary as i64);
        out.set("secondary", sample.secondary as i64);
        out.set("primary_name", sample.primary.name());
        out.set("secondary_name", sample.secondary.name());
        out.set("blend", sample.blend);
        out
    }

    /// Returns the whole biome map for the terrain debug view: `data`, one class id byte per
    /// terrain sample, row-major (an R8 image of `width` x `height`); `bounds`, the image's world
    /// rectangle `(min_x, min_z, size_x, size_z)` with each texel centred on its sample; and
    /// `revision`. O(samples), built off the core lock.
    #[func]
    pub fn get_biome_debug_map(&self) -> VarDictionary {
        let map = self.biome_map();
        let (width, height) = map.grid_dimensions();
        let (origin_x, origin_z) = map.origin();
        let cell = map.cell_m();
        let mut out = VarDictionary::new();
        out.set("data", PackedByteArray::from(map.clone_dense()));
        out.set("width", width as i64);
        out.set("height", height as i64);
        out.set(
            "bounds",
            Vector4::new(
                origin_x - cell * 0.5,
                origin_z - cell * 0.5,
                width as f32 * cell,
                height as f32 * cell,
            ),
        );
        out.set("revision", map.revision() as i64);
        out
    }

    /// Native sample-centred RGBA8 floor grid for a terrain patch, padded for border warp.
    /// R forest, G dry share within forest, B shore, A class id. O(samples) off the core lock.
    #[func]
    pub fn get_biome_patch(&self, key: Vector2i) -> VarDictionary {
        let Some((map, (bounds, ..))) = self.biome_patch_grid(key) else {
            return VarDictionary::new();
        };
        let mut out = floor::grid(&map, bounds);
        out.set("revision", map.revision() as i64);
        out.set("generation", patch_generation(&map, bounds) as i64);
        out
    }

    /// Changes exactly when the biome brush or an undo changed a sample that terrain patch
    /// `key`'s biome texture reads, also inside a stroke (`VEG-53`): the renderer re-asks
    /// [`Self::get_biome_patch`] then. -1 outside the world or before the first snapshot.
    /// O(storage chunks under the patch), from the render snapshot without the core lock.
    #[func]
    pub fn get_biome_patch_generation(&self, key: Vector2i) -> i64 {
        self.biome_patch_grid(key)
            .map_or(-1, |(map, (bounds, ..))| patch_generation(&map, bounds) as i64)
    }

    /// Advances with every stamp of the biome brush that changed a class and with every undo of
    /// one, also inside a stroke, while [`Self::get_biome_map_revision`] moves once a stroke: what
    /// a live view of the painting polls. O(1), from the render snapshot.
    #[func]
    pub fn get_biome_edit_generation(&self) -> i64 {
        self.biome_map().edit_generation() as i64
    }

    /// One stamp of the biome brush (`VEG-53`): paints class `class` on every sample within
    /// `radius` (up to 256 m) of `pos` (x world x, y world z) except water, over whatever the
    /// rules or open data gave. Pass the gesture's own `stroke` id on every stamp of a held drag
    /// so the drag undoes as one step, and call [`Self::end_biome_stroke`] when it ends; zero is
    /// a standalone stamp. `wait`: a click waits for the core; a drag's stamp (`false`) answers
    /// `busy` while the simulation holds it and paints on a later frame.
    ///
    /// Returns `changed` (samples whose class changed), `refusal` (0 none, 1 a class that cannot
    /// be painted, 2 outside the map, 3 only water under the brush) and `busy`. The trees of the
    /// touched vegetation patches regrow with the new class; the map's revision moves when the
    /// stroke ends. O(samples in the disc).
    #[func]
    pub fn paint_biome(
        &self,
        pos: Vector2,
        radius: f32,
        class: i64,
        stroke: i64,
        wait: bool,
    ) -> VarDictionary {
        let mut out = VarDictionary::new();
        let Some(mut core) = self.lock_core_if(wait) else {
            out.set("busy", true);
            return out;
        };
        let class = u8::try_from(class).unwrap_or(u8::MAX);
        // The published map is the core's, shared: taken back first, the stamp writes the map in
        // place instead of copying it (`Arc::make_mut`). A payload worker's reader still holding
        // it makes the copy, as before. Readers meanwhile take the core's map.
        drop(self.snapshot.write().unwrap().biome_map.take());
        let result = core.paint_biome_internal(pos, radius, class, stroke as u64);
        let map = Arc::clone(&core.biome_map);
        drop(core);
        self.publish_biome_map(map);
        let (changed, refusal) = match result {
            Ok(stamp) => (stamp.changed, 0),
            Err(refusal) => (0, refusal as i64),
        };
        out.set("changed", changed as i64);
        out.set("refusal", refusal);
        out.set("busy", false);
        out
    }

    /// Ends the biome brush's open stroke: the map's revision moves once when the stroke changed
    /// a class, so products keyed on it rebuild. Returns whether it moved. Waits for the core.
    #[func]
    pub fn end_biome_stroke(&self) -> bool {
        let mut core = self.lock_core();
        // Taken back first as in `paint_biome`, so the revision moves without a copy.
        drop(self.snapshot.write().unwrap().biome_map.take());
        let moved = core.end_biome_stroke_internal();
        let map = Arc::clone(&core.biome_map);
        drop(core);
        self.publish_biome_map(map);
        moved
    }

    /// The debug view's colour of every class, by class id: what the biome view
    /// (`BIOME_DEBUG_COLORS` in `terrain_surface.gdshaderinc`) draws and the brush shows. O(1).
    #[func]
    pub fn get_biome_debug_colors(&self) -> PackedColorArray {
        crate::simulation::biome::BIOME_DEBUG_RGB
            .iter()
            .map(|&[r, g, b]| Color::from_rgba8(r, g, b, 255))
            .collect()
    }

    /// The biome brush's largest radius, in metres.
    #[func]
    pub fn get_biome_brush_max_radius(&self) -> f32 {
        MAX_BIOME_BRUSH_RADIUS_M
    }

    /// The same floor weights as a terrain patch for a padded plant placement rectangle.
    /// Empty for invalid rectangles or more than 4096 samples on either axis.
    #[func]
    pub fn get_floor_blend(&self, rect: Rect2) -> VarDictionary {
        let Some((bounds, ..)) = vegetation_api::rect_texel_grid(rect) else {
            return VarDictionary::new();
        };
        floor::grid(&self.biome_map(), bounds)
    }

    /// Primary class probes on the land cover grid, one byte per 8 m texel centre.
    #[func]
    pub fn get_biome_grid(&self, rect: Rect2) -> VarDictionary {
        let mut out = VarDictionary::new();
        let Some((bounds, width, height)) = vegetation_api::rect_texel_grid(rect) else {
            return out;
        };
        let map = self.biome_map();
        let bytes = vegetation_api::biome_texels(&map, bounds, width, height);
        out.set("bytes", PackedByteArray::from(bytes));
        out.set("origin", Vector2::new(bounds.x, bounds.y));
        out.set("texel_m", bounds.z / width as f32);
        out.set("width", width as i64);
        out.set("height", height as i64);
        out.set("revision", map.revision() as i64);
        out
    }

    /// Returns the biome map's revision, which changes whenever the map is replaced, once a
    /// biome brush stroke when it ends, and once an undo of one.
    #[func]
    pub fn get_biome_map_revision(&self) -> i64 {
        self.biome_map().revision() as i64
    }

    /// The revision the biome map was installed at: it moves when the map is rederived or a
    /// world loads, never with the brush or its undo. While it stands, a product compares
    /// [`Self::get_biome_generation`] over what it read to know whether a stroke reached it.
    #[func]
    pub fn get_biome_map_installed_revision(&self) -> i64 {
        self.biome_map().installed_revision() as i64
    }

    /// Changes when the biome brush or an undo changed a sample in the `span` metre square at
    /// `origin` (`VEG-53`) or within a beach's reach of it (`VEG-58`), also inside a stroke; -1
    /// for a bad rect. O(generation blocks under the square), from the render snapshot without the core lock.
    #[func]
    pub fn get_biome_generation(&self, origin: Vector2, span: f32) -> i64 {
        if !origin.is_finite() || !span.is_finite() || span <= 0.0 {
            return -1;
        }
        biome_generation(&self.biome_map(), origin, span)
    }

    /// [`Self::get_biome_generation`] for the classes alone, which a terrain stroke leaves while
    /// it moves the exposed bedrock: what a product of [`Self::get_floor_blend`] keys on.
    #[func]
    pub fn get_biome_class_generation(&self, origin: Vector2, span: f32) -> i64 {
        if !origin.is_finite() || !span.is_finite() || span <= 0.0 {
            return -1;
        }
        let pad = crate::simulation::biome::beach::REACH_M;
        self.biome_map().class_generation_over(
            (origin.x - pad, origin.y - pad),
            (origin.x + span + pad, origin.y + span + pad),
        ) as i64
    }
}

// [`SimulationNode::get_biome_generation`] of `map`, over a good square.
pub(super) fn biome_generation(map: &BiomeMap, origin: Vector2, span: f32) -> i64 {
    let pad = crate::simulation::biome::beach::REACH_M;
    map.generation_over(
        (origin.x - pad, origin.y - pad),
        (origin.x + span + pad, origin.y + span + pad),
    ) as i64
}

// Include the bracketing samples, the forest kernel on their far side and a beach's reach.
fn patch_generation(map: &BiomeMap, bounds: Vector4) -> u64 {
    let pad = map.cell_m() + crate::simulation::biome::beach::REACH_M;
    map.class_generation_over(
        (bounds.x - pad, bounds.y - pad),
        (bounds.x + bounds.z + pad, bounds.y + bounds.w + pad),
    )
}

impl SimulationNode {
    // The map and patch `key`'s texel grid from the render snapshot, so a patch build never waits
    // for the core.
    fn biome_patch_grid(&self, key: Vector2i) -> Option<(Arc<BiomeMap>, (Vector4, usize, usize))> {
        let (map, world_size, span) = {
            let snapshot = self.snapshot.read().unwrap();
            (
                snapshot.biome_map.clone(),
                snapshot.terrain_world_size,
                snapshot.terrain_cell_m * snapshot.terrain_patch_interval_cells as f32,
            )
        };
        let grid = vegetation_api::patch_texel_grid(world_size, span, key)?;
        Some((map?, grid))
    }

    // Puts a brush edit's map in the render snapshot at once, so this frame's queries read it
    // rather than the next tick's snapshot.
    fn publish_biome_map(&self, map: Arc<BiomeMap>) {
        self.snapshot.write().unwrap().biome_map = Some(map);
    }

    // The current map from the render snapshot, so no query waits for the core; the core's own
    // before the first snapshot.
    pub(super) fn biome_map(&self) -> Arc<BiomeMap> {
        let published = self.snapshot.read().unwrap().biome_map.clone();
        published.unwrap_or_else(|| Arc::clone(&self.lock_core().biome_map))
    }
}
