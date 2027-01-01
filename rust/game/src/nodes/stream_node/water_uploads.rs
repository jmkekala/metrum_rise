// SPDX-License-Identifier: GPL-3.0-or-later

//! The water patches' meshes in the streaming node's frame (`RENDER-58`): the node tells the book
//! ([`MeshBook`]) what its units did with a patch, hangs the built meshes on the patches' nodes
//! through `water.gd`'s `stream_set_mesh`, within the frame's one install budget, and starts the
//! jobs of those still wanted. Every uploaded surface is made here; a patch wet all over shares one
//! grid with the others of its size and step.
//!
//! [`MeshBook`]: crate::nodes::simulation_node::async_terrain::WaterMeshes

use super::*;
use crate::nodes::sim::render::stream::schedule::Clock;
use crate::nodes::sim::render::water::CachedWaterPatchMesh;
use crate::nodes::simulation_node::async_terrain::{ReadyMesh, WaterMeshes};
use godot::classes::ArrayMesh;
use godot::classes::mesh::{ArrayType, PrimitiveType};
use std::collections::HashMap;

/// The detail steps whose full grids are made before the first patch draws.
const GRID_STEPS: [usize; 4] = [1, 2, 4, 8];

/// The node's side of the water meshes' book.
#[derive(Default)]
pub(super) struct WaterUploads {
    // The book, once a world's patches started.
    meshes: Option<WaterMeshes>,
    // The full grids by vertices, indices and side lengths (their bits).
    grids: HashMap<(usize, usize, [u32; 2]), Gd<ArrayMesh>>,
    // The frame's uploads: how many, their microseconds, and whether the budget held a hole's back.
    frame_units: u32,
    frame_us: f64,
    holes_deferred: bool,
    // Reused storage.
    ready: Vec<ReadyMesh>,
    news: Vec<(TerrainKey, WaterState)>,
}

impl WaterUploads {
    pub(super) fn attach(&mut self, meshes: WaterMeshes) {
        meshes.lock().reset();
        self.meshes = Some(meshes);
    }

    /// Starts over on a world's patch grid, its full grids made. `O(patches)`, once a water reset.
    pub(super) fn reset(&mut self, grid: Option<PatchGrid>) {
        if let Some(meshes) = self.meshes.as_ref() {
            meshes.lock().reset();
        }
        if let Some(grid) = grid {
            for step in GRID_STEPS {
                let (interval, span) = (grid.interval.max(1) as usize, grid.span() as f32);
                shared_mesh(&mut self.grids, &CachedWaterPatchMesh::full_grid(interval, span, step));
            }
        }
    }

    pub(super) fn begin_frame(&mut self) {
        (self.frame_units, self.frame_us, self.holes_deferred) = (0, 0.0, false);
    }

    /// The frame's uploads so far, microseconds.
    pub(super) fn frame_us(&self) -> f64 {
        self.frame_us
    }

    /// Whether the last frame's budget held the mesh of a hole back.
    pub(super) fn holes_deferred(&self) -> bool {
        self.holes_deferred
    }

    /// The bytes of the meshes the nodes hold: the patches' own, and the kept ones'. `O(1)`.
    pub(super) fn bytes(&self) -> [u64; 2] {
        self.meshes.as_ref().map_or([0; 2], |meshes| meshes.lock().bytes())
    }

    /// Starts the jobs of the meshes wanted now, nearest `eye` first.
    pub(super) fn start(&self, preload: bool, grid: PatchGrid, eye: Option<[f32; 3]>) {
        if let Some(meshes) = self.meshes.as_ref() {
            meshes.start(preload.then_some(&grid), &from_eye(&grid, eye));
        }
    }
}

// The squared ground distance of a patch's centre from `eye` (0 without one).
fn from_eye(grid: &PatchGrid, eye: Option<[f32; 3]>) -> impl Fn(TerrainKey) -> f64 + '_ {
    move |key| {
        let Some(eye) = eye else { return 0.0 };
        let [x, z] = grid.centre(key);
        let (x, z) = (f64::from(x) - f64::from(eye[0]), f64::from(z) - f64::from(eye[2]));
        x * x + z * z
    }
}

// The resource of `mesh`: the grid its look-alikes share, or its own.
fn shared_mesh(
    grids: &mut HashMap<(usize, usize, [u32; 2]), Gd<ArrayMesh>>,
    mesh: &CachedWaterPatchMesh,
) -> Gd<ArrayMesh> {
    if !mesh.is_full_grid() {
        return array_mesh(mesh);
    }
    let sides = [mesh.world_size_x, mesh.world_size_z].map(f32::to_bits);
    grids
        .entry((mesh.vertices.len(), mesh.indices.len(), sides))
        .or_insert_with(|| array_mesh(mesh))
        .clone()
}

// Uploads `mesh`. One without a triangle (every wet cell dropped) has no surface.
fn array_mesh(mesh: &CachedWaterPatchMesh) -> Gd<ArrayMesh> {
    let mut resource = ArrayMesh::new_gd();
    if mesh.vertices.is_empty() {
        return resource;
    }
    let mut arrays = VarArray::new();
    arrays.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
    let mut set = |at: ArrayType, array: Variant| arrays.set(at.ord() as usize, &array);
    set(ArrayType::VERTEX, PackedVector3Array::from(mesh.vertices.as_slice()).to_variant());
    set(ArrayType::NORMAL, PackedVector3Array::from(mesh.normals.as_slice()).to_variant());
    set(ArrayType::TEX_UV, PackedVector2Array::from(mesh.uvs.as_slice()).to_variant());
    if !mesh.indices.is_empty() {
        set(ArrayType::INDEX, PackedInt32Array::from(mesh.indices.as_slice()).to_variant());
    }
    resource.add_surface_from_arrays(PrimitiveType::TRIANGLES, &arrays);
    resource
}

// The counters `water.gd` keeps of the mesh its node draws, for its debug lines.
fn mesh_stats(mesh: &CachedWaterPatchMesh) -> VarDictionary {
    let stats = &mesh.stats;
    let mut out = VarDictionary::new();
    for (name, count) in [
        ("lod_step", mesh.key.lod_step),
        ("cells_total", stats.cells_total),
        ("full_cells", stats.full_cells),
        ("partial_cells", stats.partial_cells),
        ("conservative_cells", stats.conservative_cells),
        ("dry_cells", stats.dry_cells),
        ("road_clipped_cells", stats.road_clipped_cells),
        ("emitted_vertices", stats.emitted_vertices),
        ("emitted_triangles", stats.emitted_triangles),
    ] {
        out.set(name, count as i64);
    }
    out
}

fn set_mesh(
    scripts: &mut Gd<Node>,
    key: TerrainKey,
    mesh: Option<Gd<ArrayMesh>>,
    stats: VarDictionary,
) {
    let key = Vector2i::new(key[0], key[1]);
    scripts.call("stream_set_mesh", &[key.to_variant(), mesh.to_variant(), stats.to_variant()]);
}

impl StreamNode {
    /// Hears what the scripts' payloads changed of the water since the last pass: the backdrop's
    /// holds read it, and a hidden patch's news ends its kept request (`TERRAIN-63`). `O(news)`.
    pub(super) fn hear_water(&mut self) {
        let Some(meshes) = self.water_meshes.meshes.as_ref() else {
            return;
        };
        meshes.lock().take_news(&mut self.water_meshes.news);
        for (key, state) in self.water_meshes.news.drain(..) {
            self.backdrop_layer.set_water_state(key, state);
            self.kept.report(key, state);
        }
    }

    /// Hangs the built meshes of `cause` on their patches' nodes, nearest first, while `account`
    /// admits them: a hole's as any unit, the frame's first always; an upgrade on the budget less
    /// the holes' reserve, or as the node's first unit of the frame; a kept one only in the room
    /// left. `O(uploads)` and the sort of those waiting, nothing without one.
    pub(super) fn upload_water_meshes(&mut self, account: PatchAccount, cause: MeshCause) {
        let reserve = self.upgrade_reserve(account);
        let eye = self.view.map(|view| view.eye);
        let uploads = &mut self.water_meshes;
        let (Some(meshes), Some(scripts), Some(grid)) =
            (uploads.meshes.as_ref(), self.water_scripts.as_mut(), self.terrain.grid())
        else {
            return;
        };
        meshes.lock().ready(cause, &from_eye(&grid, eye), &mut uploads.ready);
        if uploads.ready.is_empty() {
            return;
        }
        let budget = match account {
            PatchAccount::Preload => &mut self.preload_budget,
            PatchAccount::Window => &mut self.post_load_budget,
            _ => &mut self.budget,
        };
        // The uploads are an owner's of their own: they never take the patch units' right to run
        // one in every frame.
        let node_units = budget.units;
        let units = if cause == MeshCause::Hole { 0 } else { node_units + uploads.frame_units };
        let mut spent = FrameBudget::within(budget, units);
        let mut left = uploads.ready.len();
        for &ReadyMesh { key, upload_bytes } in &uploads.ready {
            let price = mesh_us(upload_bytes);
            let admitted = match cause {
                _ if account == PatchAccount::Unbudgeted => true,
                MeshCause::Hole => spent.admits(price),
                MeshCause::Upgrade => spent.admits_upgrade(price, reserve),
                MeshCause::Kept => spent.fits(price + reserve),
            };
            if !admitted {
                break;
            }
            left -= 1;
            let start = self.clock.now_us();
            let taken = meshes.lock().take(key);
            let Some(taken) = taken else { continue };
            let mesh = shared_mesh(&mut uploads.grids, &taken.mesh);
            set_mesh(scripts, key, Some(mesh), mesh_stats(&taken.mesh));
            // The patch's first mesh: its ground, held for it, draws from this pass on
            // (`TERRAIN-58`), and a kept request is answered.
            if taken.first {
                self.backdrop_layer.set_water_state(key, WaterState::Mesh);
                self.kept.report(key, WaterState::Mesh);
            }
            let us = self.clock.now_us() - start;
            spent.record(price, us);
            if matches!(account, PatchAccount::Frame | PatchAccount::Unbudgeted) {
                with_ledger(self.ledger_frame, |ledger| ledger.charge(Owner::Water, price, us));
            }
            meshes.lock().note_upload(cause, us);
            uploads.frame_units += 1;
            uploads.frame_us += us;
        }
        uploads.holes_deferred |= cause == MeshCause::Hole && left > 0;
        *budget = FrameBudget::within(&spent, node_units);
    }
}

/// The water's executor (`TERRAIN-58`): its payloads' jobs and `water.gd`'s units. The book hears of
/// every unit after its script call and answers the patch's water, where the terrain's units answer
/// a surface generation (the water's is not used, -1); the answers are kept for the backdrop's holds.
pub(super) struct WaterExecutor<'a, 'b> {
    pub(super) scripts: ScriptExecutor<'a>,
    pub(super) payloads: Option<&'a PatchPayloads>,
    pub(super) meshes: &'b WaterUploads,
    pub(super) answers: &'b mut Vec<(TerrainKey, WaterState)>,
}

impl PatchExecutor for WaterExecutor<'_, '_> {
    fn request(&mut self, keys: &[i32], prewarm: bool) {
        if let Some(payloads) = self.payloads {
            payloads.request_water(keys, prewarm);
        }
    }

    fn activate(&mut self, key: TerrainKey, step: u8) -> (Activation, i64) {
        let (done, _) = self.scripts.activate(key, step);
        if done == Activation::Done
            && let Some(meshes) = self.meshes.meshes.as_ref()
        {
            let state = meshes.lock().show(key, usize::from(step));
            self.answers.extend(state.map(|state| (key, state)));
        }
        (done, -1)
    }

    fn deactivate(&mut self, key: TerrainKey) {
        self.scripts.deactivate(key);
        if let Some(meshes) = self.meshes.meshes.as_ref() {
            meshes.lock().hide(key);
        }
    }

    fn build(&mut self, key: TerrainKey, step: u8) -> Option<i64> {
        self.scripts.build(key, step)?;
        if let Some(meshes) = self.meshes.meshes.as_ref() {
            let state = meshes.lock().built(key);
            self.answers.extend(state.map(|state| (key, state)));
        }
        Some(-1)
    }

    fn set_lod(&mut self, key: TerrainKey, step: u8) {
        self.scripts.set_lod(key, step);
        if let Some(meshes) = self.meshes.meshes.as_ref() {
            meshes.lock().set_step(key, usize::from(step));
        }
    }

    fn release(&mut self, key: TerrainKey) -> Release {
        let release = self.scripts.release(key);
        if release == Release::Done
            && let Some(meshes) = self.meshes.meshes.as_ref()
        {
            meshes.lock().release(key);
        }
        release
    }
}

/// The kept water meshes' executor (`TERRAIN-63`): the book takes their requests and gives their
/// meshes up; the patches that did are kept for the backdrop.
pub(super) struct KeptWaterExecutor<'a, 'b> {
    pub(super) scripts: &'a mut Gd<Node>,
    pub(super) meshes: &'b WaterUploads,
    pub(super) dropped: &'b mut Vec<TerrainKey>,
}

impl KeptExecutor for KeptWaterExecutor<'_, '_> {
    fn request(&mut self, keys: &[i32], refused: &mut Vec<i32>) {
        if let Some(meshes) = self.meshes.meshes.as_ref() {
            meshes.lock().ask_kept(keys, refused);
        }
    }

    fn drop_mesh(&mut self, key: TerrainKey) -> Option<u64> {
        let freed = self.meshes.meshes.as_ref()?.lock().drop_kept(key)?;
        set_mesh(self.scripts, key, None, VarDictionary::new());
        self.dropped.push(key);
        Some(freed)
    }
}
