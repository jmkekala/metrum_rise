// SPDX-License-Identifier: GPL-3.0-or-later

//! The forest floor in the streaming node's frame (`RENDER-161`): `understory_floor.gd` hands over
//! the pack it loaded and holds its resources alive; the book ([`FloorBook`]) chooses the chunks,
//! asks the simulation's background for them and draws them through a backend of its own, after the
//! vegetation's installs and within the frame's one install budget. The terrain tells its strokes
//! when they move, and is asked how it draws the patches under a chunk being asked for. No object is
//! made a chunk but the server's own.

use super::*;
use crate::nodes::sim::render::stream::layers::floor::{
    FloorBook, FloorFrame, FloorJobs, FloorLook, FloorReach, FloorView, Key, MASK_SIDE, ModelLook,
    PARAMETERS, Strokes,
};
use crate::nodes::sim::render::stream::schedule::Clock;
use crate::nodes::simulation_node::vegetation_api::FloorFeed;
use crate::nodes::simulation_node::vegetation_api::floor_layout::{
    CHUNK_M, Drawn, DrawnPatch, FAR_CHUNK_M, FloorCatalogue, FloorLevel,
};
use crate::nodes::simulation_node::vegetation_api::floor_readings::Taken;
use godot::classes::image::Format;
use godot::classes::{Image, ImageTexture, Node3D, ShaderMaterial};
use std::sync::Arc;

/// The materials the catalogue lists: the plants' cards, the water's, the far water's, the duff's.
const MATERIALS: usize = 4;

/// The node's side of the forest floor.
#[derive(Default)]
pub(super) struct FloorStage {
    // None without a vegetation pack, and until the script has loaded it.
    floor: Option<Floor>,
    // Kept for a floor that is attached later.
    strokes: Strokes,
    fresh: bool,
    // The last frame's work, and its main-thread time.
    frame: FloorFrame,
    frame_us: f64,
}

struct Floor {
    book: FloorBook,
    backend: GodotBackend,
    jobs: Jobs,
    // The script: it streams while this processes and draws while this is visible.
    node: Gd<Node3D>,
    // The grass's mask.
    mask: Option<Gd<ImageTexture>>,
}

// The chunks' way to the background, and to the terrain that they stand on.
struct Jobs {
    feed: FloorFeed,
    terrain: Option<Gd<Node>>,
    grid: Option<PatchGrid>,
    // Whether the far chunks stand on the drawn ground too.
    has_groups: bool,
}

impl Jobs {
    // How the terrain draws each patch that the square meets. O(patches it meets).
    fn drawn(&mut self, origin: Vector2, span: f32) -> Option<Drawn> {
        let (terrain, grid) = (self.terrain.as_mut()?, self.grid?);
        let (world, side) = (Vector2::from_array(grid.world), grid.span() as f32);
        let patch = |at: Vector2| {
            let at = (at + world * 0.5) / side;
            (at.x.floor() as i32, at.y.floor() as i32)
        };
        let (first, last) = (patch(origin), patch(origin + Vector2::splat(span)));
        let mut patches = Vec::new();
        for z in first.1..=last.1 {
            for x in first.0..=last.0 {
                let key = Vector2i::new(x, z);
                let answer = terrain.call("drawn_ground", &[key.to_variant()]);
                patches.push(DrawnPatch::read(key, &answer.try_to().ok()?)?);
            }
        }
        Some(Drawn::new(world, side, patches))
    }
}

impl FloorJobs for Jobs {
    fn ask(&mut self, key: Key, level: FloorLevel) -> i64 {
        let key = Vector2i::new(key.0, key.1);
        let span = if level == FloorLevel::Far { FAR_CHUNK_M } else { CHUNK_M };
        let stands = level != FloorLevel::Far || self.has_groups;
        let origin = Vector2::new(key.x as f32, key.y as f32) * span;
        let drawn = if stands { self.drawn(origin, span) } else { None };
        self.feed.ask(key, level, drawn)
    }

    fn take(&mut self, serial: i64) -> Taken {
        self.feed.take(serial)
    }

    fn cancel(&mut self, serial: i64) {
        self.feed.cancel(serial);
    }

    fn settle_strokes(&mut self) -> bool {
        self.terrain.as_mut().is_none_or(|terrain| {
            terrain.call("drop_released_strokes", &[]).try_to().unwrap_or(true)
        })
    }
}

// The script's catalogue: what the layouts read, what the draws take, and how far the levels reach.
struct Pack {
    layouts: FloorCatalogue,
    look: FloorLook,
    reach: FloorReach,
    meshes: Vec<Rid>,
    materials: Vec<Rid>,
    patches: Option<Gd<ShaderMaterial>>,
}

impl Pack {
    fn read(from: &VarDictionary) -> Option<Self> {
        let layouts = FloorCatalogue::read(from)?;
        let float = |key: &str| from.get(key)?.try_to::<f64>().ok().map(|value| value as f32);
        let floats = |key: &str| from.get(key)?.try_to::<PackedFloat32Array>().ok();
        let bytes = |key: &str| from.get(key)?.try_to::<PackedByteArray>().ok();
        let rids = |key: &str| -> Option<Vec<Rid>> {
            Some(from.get(key)?.try_to::<Array<Rid>>().ok()?.iter_shared().collect())
        };
        let (casts, open, sways) = (bytes("casts")?, bytes("open_sky")?, floats("mesh_sways")?);
        let patches = from.get("patch_material")?.try_to::<Gd<ShaderMaterial>>().ok();
        let switches: Vec<f32> = layouts.switches_m().collect();
        let count = switches.len();
        let (meshes, materials) = (rids("meshes")?, rids("materials")?);
        let sized = [casts.len(), open.len(), sways.len() / 2] == [count; 3]
            && meshes.len() == 2 * count + 2
            && materials.len() == MATERIALS;
        let models = sized.then(|| {
            let look = |(i, switch_m)| ModelLook {
                switch_m,
                casts: casts[i] != 0,
                sway_m: [sways[2 * i], sways[2 * i + 1]],
                open_sky: open[i] != 0,
            };
            switches.into_iter().enumerate().map(look).collect()
        })?;
        let reach = FloorReach {
            bands_m: floats("bands_m")?.to_vec(),
            cards_m: float("cards_m")?,
            near_m: float("near_m")?,
            far_m: float("far_m")?,
            has_patches: patches.is_some(),
        };
        let look = FloorLook { models, cards_m: reach.cards_m, ..FloorLook::default() };
        reach.is_whole().then_some(Self { layouts, look, reach, meshes, materials, patches })
    }
}

impl Floor {
    // Lays the mask into its texture and has the script hand it to the grass.
    fn hand_mask(&mut self) {
        let (texels, bounds) = self.book.mask();
        let side = MASK_SIDE as i32;
        let texels = PackedByteArray::from(texels);
        let image = Image::create_from_data(side, side, false, Format::R8, &texels);
        let Some(image) = image else { return };
        match self.mask.as_mut() {
            Some(mask) => mask.update(&image),
            None => self.mask = ImageTexture::create_from_image(&image),
        }
        let (corner, side) = (bounds.corner, bounds.side_m);
        let over = Vector4::new(corner.x, corner.y, side, side);
        self.node.call("thin_grass", &[self.mask.to_variant(), over.to_variant()]);
    }

    fn clear(&mut self) {
        self.book.clear(&mut self.backend, &mut self.jobs);
        self.jobs.feed.set_catalogue(None);
    }
}

impl FloorStage {
    /// For a viewport that draws motion vectors.
    pub(super) fn set_fresh(&mut self, fresh: bool) {
        self.fresh = fresh;
        if let Some(floor) = self.floor.as_mut() {
            floor.book.set_fresh(fresh);
        }
    }

    /// The pooled draws' census.
    pub(super) fn census(&self) -> VarDictionary {
        let floor = self.floor.as_ref();
        floor.map_or_else(VarDictionary::new, |floor| slot_census(floor.book.pool()))
    }

    /// The floor leaves, its draws freed.
    pub(super) fn detach(&mut self) {
        if let Some(mut floor) = self.floor.take() {
            floor.clear();
        }
    }

    /// The last frame's work for the perf channel, if it had any: its milliseconds and its counts.
    pub(super) fn perf(&self) -> Option<(f64, VarDictionary)> {
        let floor = self.floor.as_ref().filter(|_| self.frame.worked)?;
        let (_, [near, far, jobs]) = floor.book.counts();
        let mut out = VarDictionary::new();
        out.set("published", i64::from(self.frame.published));
        out.set("ask_ms", self.frame.ask_us / 1000.0);
        out.set("publish_ms", self.frame.publish_us / 1000.0);
        out.set("near", near as i64);
        out.set("far", far as i64);
        out.set("jobs", jobs as i64);
        Some((self.frame_us / 1000.0, out))
    }
}

#[godot_api(secondary)]
impl StreamNode {
    /// Draws the forest floor of the pack that `floor` (`understory_floor.gd`) loaded, from
    /// `simulation`'s chunks, on the ground as `terrain` draws it (null: the graded ground alone),
    /// in place of any before. `catalogue` is the script's `_catalogue`, whose resources it keeps
    /// alive until [`Self::detach_floor`]. False, drawing nothing, when it does not fit together.
    #[func]
    pub fn attach_floor(
        &mut self,
        floor: Gd<Node3D>,
        simulation: Gd<SimulationNode>,
        terrain: Option<Gd<Node>>,
        catalogue: VarDictionary,
    ) -> bool {
        self.floor.detach();
        let scenario = floor.get_world_3d().map(|world| world.get_scenario());
        let (Some(scenario), Some(pack)) = (scenario, Pack::read(&catalogue)) else {
            return false;
        };
        let mut backend = GodotBackend::new(scenario);
        backend.set_catalogue(
            pack.meshes,
            pack.materials,
            PARAMETERS.iter().map(|&name| StringName::from(name)).collect(),
        );
        if let Some(material) = pack.patches.as_ref() {
            backend.set_model_material(material);
        }
        let feed = simulation.bind().floor_feed();
        let has_groups = pack.layouts.has_groups();
        feed.set_catalogue(Some(Arc::new(pack.layouts)));
        let mut book = FloorBook::new(pack.reach, pack.look);
        book.set_fresh(self.floor.fresh);
        book.set_strokes(self.floor.strokes);
        let jobs = Jobs { feed, terrain, grid: None, has_groups };
        self.floor.floor = Some(Floor { book, backend, jobs, node: floor, mask: None });
        true
    }

    /// Frees what the forest floor draws and stops its streaming.
    #[func]
    pub fn detach_floor(&mut self) {
        self.floor.detach();
    }

    /// Starts the forest floor over for a loaded world: no chunk of the last one stays. `O(chunks)`.
    #[func]
    pub fn reset_floor(&mut self) {
        if let Some(floor) = self.floor.floor.as_mut() {
            floor.book.reset(&mut floor.backend, &mut floor.jobs);
        }
    }

    /// Takes the terrain brush's strokes whenever they moved: those begun, those released, and the
    /// world XZ a held one has changed (`TERRAIN-105`). Chunks under a held one wait, and one read
    /// before a release is asked for again. `O(1)`.
    #[func]
    pub fn set_floor_strokes(&mut self, begun: i64, released: i64, held: Rect2) {
        let held = (released < begun).then_some(held);
        let strokes = Strokes { number: begun, released, held };
        self.floor.strokes = strokes;
        if let Some(floor) = self.floor.floor.as_mut() {
            floor.book.set_strokes(strokes);
        }
    }

    /// The loose stones of the forest floor that a car's circle with its middle at world XZ `at` can
    /// touch: x, y, z and radius each. `O(1)`.
    #[func]
    pub fn solid_stones_at(&self, at: Vector2) -> PackedVector4Array {
        let floor = self.floor.floor.as_ref();
        floor.map_or_else(PackedVector4Array::new, |floor| floor.book.solid_stones_at(at).collect())
    }

    /// The forest floor's chunks for the tests: `built` since it was attached, `near`, `far` and
    /// `jobs` now, and whether it `rests`. Empty without a floor. `O(1)`.
    #[func]
    pub fn get_floor_status(&self) -> VarDictionary {
        let mut out = VarDictionary::new();
        if let Some(floor) = self.floor.floor.as_ref() {
            let (built, [near, far, jobs]) = floor.book.counts();
            for (name, count) in
                [("built", built as i64), ("near", near as i64), ("far", far as i64), ("jobs", jobs as i64)]
            {
                out.set(name, count);
            }
            out.set("rests", floor.book.rests());
        }
        out
    }

    /// The mesh of the duff that near chunk `key` draws, for the tests; invalid without one.
    #[func]
    pub fn get_floor_duff(&self, key: Vector2i) -> Rid {
        let floor = self.floor.floor.as_ref();
        floor.and_then(|floor| floor.book.duff_mesh((key.x, key.y))).map_or(Rid::Invalid, Rid::new)
    }
}

impl StreamNode {
    /// The floor's frame (the frame's first pass, after the vegetation's installs): its fades always,
    /// its chunks as far as the frame's budget goes, the first of a frame whatever is left of it.
    /// Charged as an owner's of its own, so that it never takes the node's right to its first unit.
    /// `O(1)` while the camera stands over a finished floor.
    pub(super) fn floor_frame(&mut self) {
        (self.floor.frame, self.floor.frame_us) = (FloorFrame::default(), 0.0);
        let Some(floor) = self.floor.floor.as_mut() else {
            return;
        };
        if !floor.node.is_instance_valid() {
            self.floor.detach();
            return;
        }
        let start = self.clock.now_us();
        let shown = floor.node.is_visible_in_tree();
        if !floor.node.is_processing() {
            if !shown {
                floor.book.hide(&mut floor.backend);
            }
            return;
        }
        let (Some(view), Some(world)) = (self.view, floor.jobs.feed.published()) else {
            return;
        };
        floor.jobs.grid = self.terrain.grid();
        let eye = Vector3::from_array(view.eye);
        let view = FloorView { eye, delta_s: self.delta as f32, shown };
        let node_units = self.budget.units;
        let mut spent = FrameBudget::within(&self.budget, 0);
        let frame = floor.book.frame(
            &mut floor.backend,
            &world,
            &mut floor.jobs,
            &view,
            &mut spent,
            &self.clock,
        );
        if !frame.worked {
            return;
        }
        if frame.mask {
            floor.hand_mask();
        }
        // Its frees and copies are in its own time already.
        floor.backend.take_free_us();
        floor.backend.take_copy_us();
        let us = self.clock.now_us() - start;
        spent.add_spent(us - (spent.measured_us - self.budget.measured_us));
        let predicted = spent.predicted_us - self.budget.predicted_us;
        with_ledger(self.ledger_frame, |ledger| ledger.charge(Owner::Floor, predicted, us));
        self.budget = FrameBudget::within(&spent, node_units);
        (self.floor.frame, self.floor.frame_us) = (frame, us);
    }
}
