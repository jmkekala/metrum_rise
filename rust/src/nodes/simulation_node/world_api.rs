// SPDX-License-Identifier: GPL-3.0-or-later

//! World editor and save/load Godot API methods.

use crate::simulation::agriculture::felling::ground::FelledGround;
use super::*;
use crate::nodes::camera_node::CameraNode;
use crate::simulation::resources::DepositKind;

impl SimulationNode {
    // The bare compartments' ground of the latest published snapshot.
    fn felled_ground(&self) -> std::sync::Arc<FelledGround> {
        std::sync::Arc::clone(&self.snapshot.read().unwrap().felled_ground)
    }
}

// What the player reads when a save held plants the game no longer has.
fn retired_plants_notice(count: usize) -> String {
    match count {
        0 => String::new(),
        1 => "1 bush in this save is no longer in the game and was removed".into(),
        n => format!("{n} bushes in this save are no longer in the game and were removed"),
    }
}

#[godot_api(secondary)]
impl SimulationNode {
    /// Resets the runtime to a new blank authored world with the given terrain settings.
    ///
    /// The cell must be 2, 4 or 8 m and both sides whole multiples of 128 m; the render
    /// patch and storage chunk are always 512 m. A world off these rules is refused (returns
    /// false; [`Self::get_world_load_error`] names the rule).
    #[func]
    pub fn create_blank_world(
        &mut self,
        width_m: f32,
        height_m: f32,
        terrain_cell_m: f32,
        base_elevation_m: f32,
    ) -> bool {
        let result = {
            let mut core = self.lock_core();
            core.create_blank_world_internal(width_m, height_m, terrain_cell_m, base_elevation_m)
        };
        match result {
            Ok(()) => {
                self.world_load_error.clear();
                self.clear_runtime_render_async_jobs();
                self.refresh_snapshot_from_core();
                true
            }
            Err(err) => self.refuse_world_load(format!("Create blank world failed: {err}")),
        }
    }

    /// Why the last [`Self::load_game`], [`Self::load_world_definition`],
    /// [`Self::start_new_game`] or [`Self::create_blank_world`] was refused, for the UI to show
    /// as it stands (an older save or world names the rule it breaks); empty after one that
    /// succeeded. A refused call leaves the running world as it was.
    #[func]
    pub fn get_world_load_error(&self) -> GString {
        GString::from(self.world_load_error.as_str())
    }

    /// One line on what the last [`Self::load_game`] left out of the save, for the UI to show
    /// once the world is up; empty when it left out nothing, and once taken.
    #[func]
    pub fn take_world_load_notice(&mut self) -> GString {
        GString::from(std::mem::take(&mut self.world_load_notice).as_str())
    }

    // Logs a refused world replacement and keeps its message for `get_world_load_error`.
    fn refuse_world_load(&mut self, message: String) -> bool {
        godot_error!("{}", message);
        self.world_load_error = message;
        false
    }

    /// Saves the current simulation and active orbit camera into a single SQLite snapshot file.
    #[func]
    pub fn save_game(&self, path: GString) -> bool {
        let camera = self
            .active_game_camera()
            .map(|camera| camera.bind().saved_state());
        match self
            .lock_core()
            .save_game_settled(&path.to_string(), camera)
        {
            Ok(()) => true,
            Err(err) => {
                godot_error!("Save failed: {}", err);
                false
            }
        }
    }

    /// Saves the current blank-world authoring state as a reusable world-definition asset.
    #[func]
    pub fn save_world_definition(&self, path: GString, name: GString) -> bool {
        match self
            .lock_core()
            .save_world_definition_internal(&path.to_string(), &name.to_string())
        {
            Ok(()) => true,
            Err(err) => {
                godot_error!("Save world definition failed: {}", err);
                false
            }
        }
    }

    /// Loads a SQLite snapshot, replaces the live world, and restores its saved orbit camera.
    #[func]
    pub fn load_game(&mut self, path: GString) -> bool {
        // To the end: the snapshot and the camera read the loaded core too.
        let _pause = crate::debug::LoadPause::start();
        let result = {
            let mut core = self.lock_core();
            core.load_game_internal(&path.to_string())
        };
        match result {
            Ok(camera_state) => {
                self.world_load_error.clear();
                let retired = self.lock_core().vegetation_edits.retired_on_load;
                self.world_load_notice = retired_plants_notice(retired);
                self.clear_runtime_render_async_jobs();
                self.refresh_snapshot_from_core();
                if let (Some(state), Some(mut camera)) = (camera_state, self.active_game_camera()) {
                    let mut camera = camera.bind_mut();
                    camera.restore_saved_state(state);
                    camera.clear_loaded_ground(self);
                }
                true
            }
            Err(err) => self.refuse_world_load(format!("Load failed: {err}")),
        }
    }

    fn active_game_camera(&self) -> Option<Gd<CameraNode>> {
        self.base().get_viewport()?.get_camera_3d()?.try_cast().ok()
    }

    /// Loads a reusable world-definition asset and replaces the live runtime with a blank city.
    ///
    /// The world starts with the shipped vegetation parameters. This is the entry point for the
    /// world editor and for benchmarks and probes, where the forest is not the subject and has
    /// to stay fixed for results to stay comparable; [`SimulationNode::start_new_game`] is what
    /// gameplay uses.
    #[func]
    pub fn load_world_definition(&mut self, path: GString) -> bool {
        self.load_world_definition_with_vegetation(path, VegetationConfig::default(), false)
    }

    /// Starts a game on a world definition with player-chosen vegetation parameters and the
    /// world's starting roads (`TERRAIN-106`).
    ///
    /// `vegetation_seed` is taken as a 64-bit integer because that is what GDScript has, and
    /// wrapped into the generator's 32-bit seed. The remaining values are sanitised in Rust, so
    /// a menu cannot start a world the generator is unable to reproduce from its save.
    #[func]
    pub fn start_new_game(
        &mut self,
        path: GString,
        vegetation_enabled: bool,
        vegetation_seed: i64,
        vegetation_coverage: f32,
        vegetation_canopy_stems_per_ha: f32,
    ) -> bool {
        let vegetation = VegetationConfig {
            enabled: vegetation_enabled,
            seed: vegetation_seed as u32,
            coverage: vegetation_coverage,
            canopy_stems_per_ha: vegetation_canopy_stems_per_ha,
        };
        self.load_world_definition_with_vegetation(path, vegetation, true)
    }

    fn load_world_definition_with_vegetation(
        &mut self,
        path: GString,
        vegetation: VegetationConfig,
        starting_roads: bool,
    ) -> bool {
        let result = {
            let _pause = crate::debug::LoadPause::start();
            let mut core = self.lock_core();
            core.load_world_definition_internal(&path.to_string(), vegetation)
                .map(|()| {
                    if !starting_roads {
                        return 0;
                    }
                    let left_out = core.lay_starting_roads_internal();
                    // After the roads, so no tree is planted on one.
                    let plants_left_out = super::vegetation_api::lay_starting_plants(&mut core);
                    if plants_left_out > 0 {
                        debug_log!("world-editor", "{plants_left_out} starting plants had no free site");
                    }
                    core.finalize_network_render_products();
                    left_out
                })
        };
        match result {
            Ok(roads_left_out) => {
                self.world_load_error.clear();
                self.world_load_notice = if roads_left_out > 0 {
                    "This map's road could not be built. Draw one in from the map's edge."
                        .to_owned()
                } else {
                    String::new()
                };
                self.clear_runtime_render_async_jobs();
                self.refresh_snapshot_from_core();
                if let Some(mut camera) = self.active_game_camera() {
                    let height_m = self.lock_core().heightmap.sample_height_world(0.0, 0.0);
                    camera.bind_mut().reset_for_world(height_m);
                }
                true
            }
            Err(err) => self.refuse_world_load(format!("Load world definition failed: {err}")),
        }
    }

    /// Starts one transient authored lake-fill preview at the clicked terrain cell.
    #[func]
    pub fn begin_world_lake_fill_preview(
        &mut self,
        pos: Vector2,
        surface_elevation_m: f32,
    ) -> VarDictionary {
        let result = {
            let mut core = self.lock_core();
            core.begin_world_lake_fill_preview_internal(pos, surface_elevation_m)
        };
        self.refresh_snapshot_from_core();
        match result {
            Ok(preview) => {
                Self::world_lake_fill_preview_dict(Some(preview), true, "lake fill preview updated")
            }
            Err(err) => {
                godot_error!("Begin world lake fill preview failed: {}", err);
                Self::world_lake_fill_preview_dict(None, false, &err)
            }
        }
    }

    /// Starts one transient authored open-water preview at the clicked terrain cell.
    #[func]
    pub fn begin_world_open_water_fill_preview(
        &mut self,
        pos: Vector2,
        surface_elevation_m: f32,
    ) -> VarDictionary {
        let result = {
            let mut core = self.lock_core();
            core.begin_world_open_water_fill_preview_internal(pos, surface_elevation_m)
        };
        self.refresh_snapshot_from_core();
        match result {
            Ok(preview) => Self::world_lake_fill_preview_dict(
                Some(preview),
                true,
                "open water preview updated",
            ),
            Err(err) => {
                godot_error!("Begin world open water preview failed: {}", err);
                Self::world_lake_fill_preview_dict(None, false, &err)
            }
        }
    }

    /// Updates the active transient lake-fill preview surface elevation.
    #[func]
    pub fn update_world_lake_fill_preview(&mut self, surface_elevation_m: f32) -> VarDictionary {
        let result = {
            let mut core = self.lock_core();
            core.update_world_lake_fill_preview_internal(surface_elevation_m)
        };
        match result {
            Ok(preview) => {
                self.refresh_snapshot_from_core();
                Self::world_lake_fill_preview_dict(Some(preview), true, "lake fill preview updated")
            }
            Err(err) => {
                godot_error!("Update world lake fill preview failed: {}", err);
                let active_preview = self.lock_core().world_water_fill_preview_internal();
                Self::world_lake_fill_preview_dict(active_preview, false, &err)
            }
        }
    }

    /// Updates the active transient open-water preview surface elevation.
    #[func]
    pub fn update_world_open_water_fill_preview(
        &mut self,
        surface_elevation_m: f32,
    ) -> VarDictionary {
        let result = {
            let mut core = self.lock_core();
            core.update_world_open_water_fill_preview_internal(surface_elevation_m)
        };
        match result {
            Ok(preview) => {
                self.refresh_snapshot_from_core();
                Self::world_lake_fill_preview_dict(
                    Some(preview),
                    true,
                    "open water preview updated",
                )
            }
            Err(err) => {
                godot_error!("Update world open water preview failed: {}", err);
                let active_preview = self.lock_core().world_water_fill_preview_internal();
                Self::world_lake_fill_preview_dict(active_preview, false, &err)
            }
        }
    }

    /// Returns the current transient lake-fill preview state.
    #[func]
    pub fn get_world_lake_fill_preview(&self) -> VarDictionary {
        let preview = self.lock_core().world_water_fill_preview_internal();
        let message = if preview.is_some() {
            "surface fill preview active"
        } else {
            "no surface fill preview is active"
        };
        Self::world_lake_fill_preview_dict(preview, true, message)
    }

    /// Returns the current transient open-water preview state.
    #[func]
    pub fn get_world_open_water_fill_preview(&self) -> VarDictionary {
        let preview = self.lock_core().world_water_fill_preview_internal();
        let message = if preview.is_some() {
            "open water preview active"
        } else {
            "no open water preview is active"
        };
        Self::world_lake_fill_preview_dict(preview, true, message)
    }

    /// Returns committed authored-world water markers for world-editor overlays.
    #[func]
    pub fn get_world_water_authoring_markers(&self) -> VarArray {
        let core = self.lock_core();
        let mut markers = VarArray::new();

        for lake in &core.world_lake_fills {
            let terrain_height_m = core
                .heightmap
                .sample_height_world(lake.world_x, lake.world_z);
            markers.push(
                &Self::world_water_authoring_marker_dict(
                    "lake_fill",
                    lake.world_x,
                    lake.world_z,
                    terrain_height_m,
                    Some(lake.surface_elevation_m),
                )
                .to_variant(),
            );
        }

        for open_water in &core.world_open_water_fills {
            let terrain_height_m = core
                .heightmap
                .sample_height_world(open_water.world_x, open_water.world_z);
            markers.push(
                &Self::world_water_authoring_marker_dict(
                    "open_water_fill",
                    open_water.world_x,
                    open_water.world_z,
                    terrain_height_m,
                    Some(open_water.surface_elevation_m),
                )
                .to_variant(),
            );
        }

        markers
    }

    /// Paints authored richness of the deposit kind `resource_id` (`coal`, `peat`) in a circular
    /// world-editor brush footprint. Returns whether a cell changed; an id no deposit has
    /// changes nothing.
    #[func]
    pub fn paint_world_deposit(
        &mut self,
        resource_id: GString,
        pos: Vector2,
        radius_m: f32,
        richness_percent: f32,
    ) -> bool {
        let Some(kind) = DepositKind::from_resource_id(&resource_id.to_string()) else {
            return false;
        };
        let mut core = self.lock_core();
        core.paint_world_deposit_internal(kind, pos, radius_m, richness_percent)
    }

    /// Erases authored richness of the deposit kind `resource_id` in a circular world-editor
    /// brush footprint; other kinds stay. Returns whether a cell changed.
    #[func]
    pub fn erase_world_deposit(
        &mut self,
        resource_id: GString,
        pos: Vector2,
        radius_m: f32,
    ) -> bool {
        let Some(kind) = DepositKind::from_resource_id(&resource_id.to_string()) else {
            return false;
        };
        let mut core = self.lock_core();
        core.erase_world_deposit_internal(kind, pos, radius_m)
    }

    /// Returns the authored richness of every deposit kind as one terrain-sized RGBA8 overlay
    /// texture payload.
    #[func]
    pub fn get_world_deposit_overlay_data(&self) -> PackedByteArray {
        self.lock_core().get_world_deposit_overlay_data_internal()
    }

    /// Returns committed coal extraction polygons as a high-resolution L8 mask.
    #[func]
    pub fn get_coal_pit_overlay_data(&self) -> PackedByteArray {
        self.lock_core().get_coal_pit_overlay_data_internal()
    }

    /// Returns committed agricultural fields as a high-resolution L8 mask.
    #[func]
    pub fn get_agriculture_field_overlay_data(&self) -> PackedByteArray {
        self.lock_core()
            .get_agriculture_field_overlay_data_internal()
    }

    /// Returns committed peat fields as a high-resolution RG8 mask, two bytes a texel: red is the
    /// coverage (read it filtered), green the field's slot, 1 to 255 and 0 for no field (read it
    /// unfiltered). It changes with [`Self::get_coal_pit_overlay_revision`].
    #[func]
    pub fn get_peat_field_overlay_data(&self) -> PackedByteArray {
        self.lock_core().get_peat_field_overlay_data_internal()
    }

    /// Returns the strips of the committed peat fields, 256 rows of four floats, one row a slot
    /// of the mask (row 0 and unused rows zeros): normal x, normal z, offset, and the length of
    /// the field's longest side in metres. `dot(xz, normal) - offset` is the distance from that
    /// side into the field. Fields after the 255th share slot 255 and its row.
    #[func]
    pub fn get_peat_field_overlay_strip_table(&self) -> PackedFloat32Array {
        self.lock_core()
            .get_peat_field_overlay_strip_table_internal()
    }

    /// Returns the pixel dimensions of the committed coal extraction mask.
    #[func]
    pub fn get_coal_pit_overlay_size(&self) -> Vector2 {
        self.lock_core().get_coal_pit_overlay_size_internal()
    }

    /// Returns the pixel dimensions of the committed agricultural field mask.
    #[func]
    pub fn get_agriculture_field_overlay_size(&self) -> Vector2 {
        self.lock_core()
            .get_agriculture_field_overlay_size_internal()
    }

    /// Returns the pixel dimensions of the committed peat field mask.
    #[func]
    pub fn get_peat_field_overlay_size(&self) -> Vector2 {
        self.lock_core().get_peat_field_overlay_size_internal()
    }

    /// Returns `(min_x, min_z, width, height)` for the committed coal extraction mask.
    #[func]
    pub fn get_coal_pit_overlay_world_bounds(&self) -> Vector4 {
        self.lock_core()
            .get_coal_pit_overlay_world_bounds_internal()
    }

    /// Returns `(min_x, min_z, width, height)` for the committed agricultural field mask.
    #[func]
    pub fn get_agriculture_field_overlay_world_bounds(&self) -> Vector4 {
        self.lock_core()
            .get_agriculture_field_overlay_world_bounds_internal()
    }

    /// Returns `(min_x, min_z, width, height)` for the committed peat field mask.
    #[func]
    pub fn get_peat_field_overlay_world_bounds(&self) -> Vector4 {
        self.lock_core()
            .get_peat_field_overlay_world_bounds_internal()
    }

    /// Returns a monotonic revision for committed coal and peat extraction visuals, from the
    /// published per-frame values (`CODE-26`): never the core lock.
    #[func]
    pub fn get_coal_pit_overlay_revision(&self) -> i64 {
        self.frame_queries().coal_pit_overlay_revision as i64
    }

    /// Returns a monotonic revision for committed agricultural field visuals, from the latest
    /// published render snapshot, so per-frame callers never wait for the core (`ROAD-55`).
    #[func]
    pub fn get_agriculture_field_overlay_revision(&self) -> i64 {
        let revision = self.snapshot.read().unwrap().agriculture_field_revision;
        i64::try_from(revision).unwrap_or(i64::MAX)
    }

    /// Returns the ground of the forest areas' bare compartments as an RG8 mask in 16 m texels,
    /// empty without a forest area: red is 255 where the forest stood and is cut (read it
    /// filtered), green the day of the cut modulo 128, plus 128 where the area's strip roads run
    /// along world z (read it unfiltered). It changes with [`Self::get_felled_ground_revision`];
    /// this and the three below read the published snapshot and never the core.
    #[func]
    pub fn get_felled_ground_data(&self) -> PackedByteArray {
        PackedByteArray::from(self.felled_ground().bytes())
    }

    /// Returns the pixel dimensions of the bare compartments' mask.
    #[func]
    pub fn get_felled_ground_size(&self) -> Vector2 {
        let [columns, rows] = self.felled_ground().size();
        Vector2::new(columns as f32, rows as f32)
    }

    /// Returns `(min_x, min_z, width, height)` of the bare compartments' mask in world metres.
    #[func]
    pub fn get_felled_ground_world_bounds(&self) -> Vector4 {
        self.felled_ground().world_bounds()
    }

    /// Returns the revision of the bare compartments' mask: it moves only when a compartment is
    /// cut or grows back, or a forest area changes.
    #[func]
    pub fn get_felled_ground_revision(&self) -> i64 {
        self.felled_ground().revision() as i64
    }

    /// Commits the active transient lake-fill preview into authored world state.
    #[func]
    pub fn commit_world_lake_fill_preview(&mut self) -> bool {
        let result = {
            let mut core = self.lock_core();
            core.commit_world_lake_fill_preview_internal()
        };
        match result {
            Ok(()) => {
                self.refresh_snapshot_from_core();
                true
            }
            Err(err) => {
                godot_error!("Commit world lake fill preview failed: {}", err);
                false
            }
        }
    }

    /// Commits the active transient open-water preview into authored world state.
    #[func]
    pub fn commit_world_open_water_fill_preview(&mut self) -> bool {
        let result = {
            let mut core = self.lock_core();
            core.commit_world_open_water_fill_preview_internal()
        };
        match result {
            Ok(()) => {
                self.refresh_snapshot_from_core();
                true
            }
            Err(err) => {
                godot_error!("Commit world open water preview failed: {}", err);
                false
            }
        }
    }

    /// Cancels the active transient lake-fill preview.
    #[func]
    pub fn cancel_world_lake_fill_preview(&mut self) -> bool {
        let cancelled = {
            let mut core = self.lock_core();
            core.cancel_world_water_fill_preview_internal()
        };
        if cancelled {
            self.refresh_snapshot_from_core();
        }
        cancelled
    }

    /// Cancels the active transient open-water preview.
    #[func]
    pub fn cancel_world_open_water_fill_preview(&mut self) -> bool {
        let cancelled = {
            let mut core = self.lock_core();
            core.cancel_world_water_fill_preview_internal()
        };
        if cancelled {
            self.refresh_snapshot_from_core();
        }
        cancelled
    }

    /// Removes the nearest authored lake fill within the given radius.
    #[func]
    pub fn remove_world_lake_fill_near(&mut self, pos: Vector2, radius_m: f32) -> bool {
        let removed = {
            let mut core = self.lock_core();
            core.remove_world_lake_fill_near_internal(pos, radius_m)
        };
        if removed {
            self.refresh_snapshot_from_core();
        }
        removed
    }

    /// Removes the nearest authored open-water fill within the given radius.
    #[func]
    pub fn remove_world_open_water_fill_near(&mut self, pos: Vector2, radius_m: f32) -> bool {
        let removed = {
            let mut core = self.lock_core();
            core.remove_world_open_water_fill_near_internal(pos, radius_m)
        };
        if removed {
            self.refresh_snapshot_from_core();
        }
        removed
    }
}
