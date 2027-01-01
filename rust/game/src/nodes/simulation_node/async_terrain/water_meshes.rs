// SPDX-License-Identifier: GPL-3.0-or-later

//! The one book of the water patches' meshes (`RENDER-58`, `docs/terrain.md` "Streaming core"):
//! what each built patch draws, the mesh its node holds and the one it waits for, the jobs that
//! build them and the built ones until their patch changes.
//!
//! - A record a built patch, and at most one request a record. A change of the record decides its
//!   request anew, so nothing else queues, and a finished mesh that is not its record's (its step,
//!   cover or depth) is never uploaded. Why a mesh is wanted ([`MeshCause`]) is read from the record.
//! - The streaming node tells the book what it did with a patch, `water.gd` what payload a patch
//!   draws ([`MeshBook::drawn`]). What that changes of a patch's water is news for the node.
//! - Nothing here waits for the simulation core: a worker that finds it busy hands its requests
//!   back. The core is never locked under the book.

use super::super::*;
use super::patch_payloads::hold_by_hold;
use crate::nodes::sim::render::stream::layers::backdrop::WaterState;
use crate::nodes::sim::render::stream::layers::terrain::{
    KEPT_WATER_STEP, PatchGrid, PatchKey, water_mesh_bytes_max,
};
use std::collections::hash_map::Entry;

/// The meshes built at once, at most: a camera move finds little in flight.
const BUILDING_MAX: usize = 48;
/// Behind the loading screen (`TERRAIN-63` round W2): the meshes built at once or waiting for their
/// upload, at most, and the bytes of the largest meshes their steps can give (a step 1 mesh is up to
/// 786 KB: a near view's arrays would else hold hundreds of megabytes).
const PRELOAD_OUT_MAX: usize = 256;
const PRELOAD_OUT_BYTES: u64 = 64 * 1024 * 1024;

/// Why a mesh is wanted, the most urgent first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum MeshCause {
    /// A shown, wet patch holds no mesh of its cover and depth.
    Hole,
    /// A shown patch holds one at another detail step.
    Upgrade,
    /// The kept meshes' book asked for it, for a hidden patch (`TERRAIN-63`).
    Kept,
}

/// How far a request is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// For a job to start.
    Waiting,
    Building,
    /// Built, for its upload.
    Ready,
    /// The core is past the record: the patch is drawn anew once its new ground or water is
    /// (`take_wet_patches_on_new_ground`, `take_water_batch`), which changes the record.
    Behind,
}

const STAGES: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Request {
    step: usize,
    stage: Stage,
}

// The mesh a node holds.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Held {
    step: usize,
    cover: u64,
    signature: u64,
    bytes: u64,
}

// A built patch.
#[derive(Default)]
struct Patch {
    // The payload it draws: the terrain generation that drops its cells, its depths' signature, and
    // whether any is water.
    cover: u64,
    signature: u64,
    wet: bool,
    shown: bool,
    step: usize,
    held: Option<Held>,
    // The held mesh came by the kept cause and the patch was not shown since.
    kept: bool,
    request: Option<Request>,
    // The built meshes of its cover and depth, one a step at most.
    meshes: Vec<Arc<CachedWaterPatchMesh>>,
}

impl Patch {
    fn state(&self) -> WaterState {
        let of_this = |held: Held| (held.cover, held.signature) == (self.cover, self.signature);
        match self.held {
            _ if !self.wet => WaterState::Dry,
            Some(held) if of_this(held) => WaterState::Mesh,
            _ => WaterState::Empty,
        }
    }

    fn cause(&self) -> MeshCause {
        match self.state() {
            _ if !self.shown => MeshCause::Kept,
            WaterState::Mesh => MeshCause::Upgrade,
            _ => MeshCause::Hole,
        }
    }

    fn mesh(&self, step: usize) -> Option<&Arc<CachedWaterPatchMesh>> {
        self.meshes.iter().find(|mesh| mesh.key.lod_step == step)
    }

    fn ask(&mut self, step: usize) {
        let stage = if self.mesh(step).is_some() { Stage::Ready } else { Stage::Waiting };
        self.request = Some(Request { step, stage });
    }

    // Brings the request in line with the record: a shown patch wants the mesh of its step, a hidden
    // one what it was asked for while it holds none.
    fn settle(&mut self) {
        let asked = self.request.map(|request| request.step);
        let wanted = match self.state() {
            WaterState::Dry => None,
            WaterState::Mesh if !self.shown => None,
            WaterState::Mesh if self.held.is_some_and(|held| held.step == self.step) => None,
            _ if self.shown => Some(self.step),
            _ => asked,
        };
        if wanted != asked {
            self.request = None;
            if let Some(step) = wanted {
                self.ask(step);
            }
        }
    }

    fn is(&self, key: &WaterPatchMeshCacheKey) -> bool {
        (key.cover_generation, key.depth_signature) == (self.cover, self.signature)
    }
}

// What the records sum up to.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Totals {
    // The bytes of the nodes' meshes: those of the kept cause last.
    bytes: [u64; 2],
    // The requests by cause and stage.
    requests: [[usize; STAGES]; 3],
}

impl Totals {
    // Counts `patch` in, or out. `O(1)`.
    fn count(&mut self, patch: &Patch, counted: bool) {
        let bytes = &mut self.bytes[usize::from(patch.kept)];
        let held = patch.held.map_or(0, |held| held.bytes);
        *bytes = if counted { *bytes + held } else { *bytes - held };
        if let Some(request) = patch.request {
            let count = &mut self.requests[patch.cause() as usize][request.stage as usize];
            *count = if counted { *count + 1 } else { *count - 1 };
        }
    }

    fn at(&self, stage: Stage) -> usize {
        self.requests.iter().map(|stages| stages[stage as usize]).sum()
    }
}

/// The book's work since the last look (the perf channel).
#[derive(Clone, Copy, Debug, Default)]
struct MeshPerf {
    // By cause: the meshes given to a job and those uploaded.
    started: [u64; 3],
    uploaded: [u64; 3],
    upload_us: f64,
    upload_max_us: f64,
    // Requests handed back because the core was busy, and wet patches shown with their mesh.
    busy: u64,
    shown_with_mesh: u64,
}

/// A built mesh that waits for its upload.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ReadyMesh {
    pub(crate) key: PatchKey,
    /// The bytes it gives the GPU; none for a full grid, which the patches share.
    pub(crate) upload_bytes: usize,
}

/// A mesh its patch's node takes.
pub(crate) struct TakenMesh {
    pub(crate) mesh: Arc<CachedWaterPatchMesh>,
    /// The patch drew no water until now.
    pub(crate) first: bool,
}

/// Why a job gave no mesh for a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::nodes::simulation_node) enum Unread {
    /// The core was busy, or its roadbed is not current: asked again.
    Busy,
    /// The core is past the record's cover or depth.
    Behind,
}

/// The records of the built patches. Every step is `O(1)` unless it says so.
#[derive(Default)]
pub(crate) struct MeshBook {
    // Which world's jobs count.
    world: u64,
    patches: HashMap<PatchKey, Patch>,
    // The patches with a request.
    open: HashSet<PatchKey>,
    totals: Totals,
    news: Vec<(PatchKey, WaterState)>,
    perf: MeshPerf,
    // Scratch: the requests in order.
    order: Vec<(MeshCause, f64, PatchKey)>,
}

impl MeshBook {
    // Changes `key`'s record, if there is one, and what follows from it.
    fn change<R>(&mut self, key: PatchKey, change: impl FnOnce(&mut Patch) -> R) -> Option<R> {
        let patch = self.patches.get_mut(&key)?;
        self.totals.count(patch, false);
        let out = change(patch);
        patch.settle();
        self.totals.count(patch, true);
        if patch.request.is_some() {
            self.open.insert(key);
        } else {
            self.open.remove(&key);
        }
        Some(out)
    }

    /// `water.gd` drew a payload on `key`: a new patch, hidden, or another cover or depth of a built
    /// one. Returns whether the node's mesh is none of its own any more and goes now: the patch is
    /// dry, or hidden. A shown wet patch keeps its old mesh until the new one comes.
    ///
    /// The news for the ground's wait (`TERRAIN-58`): a patch that dried has nothing to draw, one
    /// that turned wet has no mesh yet, and its ground waits for it. A shown patch whose mesh went
    /// stale gives none, so its ground stays drawn: no wait under every edit near water. A hidden one
    /// gives news even of an unchanged state: it ends its kept request (`TERRAIN-63`).
    pub(in crate::nodes::simulation_node) fn drawn(
        &mut self,
        key: PatchKey,
        cover: u64,
        signature: u64,
        wet: bool,
    ) -> bool {
        if let Entry::Vacant(place) = self.patches.entry(key) {
            place.insert(Patch { cover, signature, wet, step: 1, ..Patch::default() });
            return false;
        }
        let drawn = self.change(key, |patch| {
            if (patch.cover, patch.signature, patch.wet) == (cover, signature, wet) {
                if let Some(request) = patch.request.as_mut().filter(|r| r.stage == Stage::Behind) {
                    request.stage = Stage::Waiting;
                }
                return (false, None);
            }
            let before = patch.state();
            (patch.cover, patch.signature, patch.wet) = (cover, signature, wet);
            patch.meshes.clear();
            patch.request = None;
            let empties = !wet || !patch.shown;
            if empties {
                patch.held = None;
                patch.kept = false;
            }
            let after = patch.state();
            let keeps_ground =
                patch.shown && before == WaterState::Mesh && after == WaterState::Empty;
            let tells = (after != before || !patch.shown) && !keeps_ground;
            (empties, tells.then_some(after))
        });
        let (empties, news) = drawn.unwrap_or_default();
        self.news.extend(news.map(|state| (key, state)));
        empties
    }

    /// `key` is shown at `step`: a kept mesh becomes the patch's own, and a missing or other step's
    /// mesh is asked for. Returns its water, none for a patch not built.
    pub(crate) fn show(&mut self, key: PatchKey, step: usize) -> Option<WaterState> {
        let (state, whole) = self.change(key, |patch| {
            patch.shown = true;
            patch.step = step;
            patch.kept = false;
            patch.settle();
            (patch.state(), patch.request.is_none())
        })?;
        self.perf.shown_with_mesh += u64::from(whole && state == WaterState::Mesh);
        Some(state)
    }

    /// `key` is hidden: nothing is asked for it, and its node keeps its mesh.
    pub(crate) fn hide(&mut self, key: PatchKey) {
        self.change(key, |patch| {
            patch.shown = false;
            patch.request = None;
        });
    }

    /// `key` was built hidden. Returns its water.
    pub(crate) fn built(&self, key: PatchKey) -> Option<WaterState> {
        self.patches.get(&key).map(Patch::state)
    }

    /// Whether the built patch `key` has water.
    pub(in crate::nodes::simulation_node) fn is_wet(&self, key: PatchKey) -> bool {
        self.patches.get(&key).is_some_and(|patch| patch.wet)
    }

    /// `key` draws at `step` from now on.
    pub(crate) fn set_step(&mut self, key: PatchKey, step: usize) {
        self.change(key, |patch| patch.step = step);
    }

    /// `key`'s node is gone, and its meshes with it.
    pub(crate) fn release(&mut self, key: PatchKey) {
        if let Some(patch) = self.patches.remove(&key) {
            self.totals.count(&patch, false);
            self.open.remove(&key);
        }
    }

    /// Asks for a kept mesh of each of `keys` (flat x, z pairs). Appends `x, z, state` for a patch
    /// that takes none to `refused`: not built (-1), shown, or not wet without a mesh. `O(keys)`.
    pub(crate) fn ask_kept(&mut self, keys: &[i32], refused: &mut Vec<i32>) {
        for &key in keys.as_chunks::<2>().0 {
            let state = self.patches.get(&key).map(|patch| (patch.state(), patch.shown));
            if state != Some((WaterState::Empty, false)) {
                let code = state.map_or(-1, |(state, _)| state.code());
                refused.extend([key[0], key[1], code]);
                continue;
            }
            self.change(key, |patch| {
                if patch.request.is_none() {
                    patch.ask(KEPT_WATER_STEP);
                }
            });
        }
    }

    /// Hidden `key` gives its kept mesh up (the memory target was passed). Returns its bytes, none
    /// without a kept mesh.
    pub(crate) fn drop_kept(&mut self, key: PatchKey) -> Option<u64> {
        self.change(key, |patch| {
            if !std::mem::take(&mut patch.kept) {
                return None;
            }
            patch.held.take().map(|held| held.bytes)
        })?
    }

    // The requests at `stage` and of `cause` (any if none) into `self.order`: by cause, then
    // nearest first, then by key. `O(requests log requests)`, nothing without one.
    fn sort_requests(
        &mut self,
        stage: Stage,
        cause: Option<MeshCause>,
        distance: &dyn Fn(PatchKey) -> f64,
    ) {
        self.order.clear();
        let waits = match cause {
            Some(cause) => self.totals.requests[cause as usize][stage as usize],
            None => self.totals.at(stage),
        };
        if waits == 0 {
            return;
        }
        let patches = &self.patches;
        self.order.extend(self.open.iter().filter_map(|key| {
            let patch = &patches[key];
            let of = patch.cause();
            (patch.request.is_some_and(|request| request.stage == stage)
                && cause.is_none_or(|cause| cause == of))
            .then(|| (of, distance(*key), *key))
        }));
        self.order
            .sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)));
    }

    // The requests a job builds now, which are on their way from here on: holes, then upgrades, then
    // kept ones, nearest first, within the bounds of meshes out. `preload` is the grid during a
    // load's preload. `O(requests log requests)`, nothing without one waiting.
    fn start(
        &mut self,
        preload: Option<&PatchGrid>,
        distance: &dyn Fn(PatchKey) -> f64,
    ) -> Vec<WaterPatchMeshCacheKey> {
        self.sort_requests(Stage::Waiting, None, distance);
        if self.order.is_empty() {
            return Vec::new();
        }
        let building = self.totals.at(Stage::Building);
        let bytes_of = |step: usize| preload.map_or(0, |grid| water_mesh_bytes_max(grid, step));
        let (mut count, mut bytes) = (BUILDING_MAX.saturating_sub(building), 0);
        if preload.is_some() {
            count = PRELOAD_OUT_MAX.saturating_sub(building + self.totals.at(Stage::Ready));
            let out = self.open.iter().filter_map(|key| self.patches[key].request);
            bytes = out
                .filter(|request| matches!(request.stage, Stage::Building | Stage::Ready))
                .map(|request| bytes_of(request.step))
                .sum();
        }
        let order = std::mem::take(&mut self.order);
        let mut started = Vec::with_capacity(count.min(order.len()));
        for &(cause, _, key) in order.iter().take(count) {
            let Some(asked) = self.change(key, |patch| {
                let request = patch.request.as_mut()?;
                bytes += bytes_of(request.step);
                if bytes > PRELOAD_OUT_BYTES {
                    return None;
                }
                request.stage = Stage::Building;
                Some(WaterPatchMeshCacheKey {
                    patch_x: key[0] as usize,
                    patch_z: key[1] as usize,
                    lod_step: request.step,
                    cover_generation: patch.cover,
                    depth_signature: patch.signature,
                })
            }) else {
                continue;
            };
            let Some(asked) = asked else { break };
            self.perf.started[cause as usize] += 1;
            started.push(asked);
        }
        self.order = order;
        started
    }

    // A job of `world` could not read what `asked` is built from. A request made since stays.
    fn unread(&mut self, world: u64, asked: &WaterPatchMeshCacheKey, why: Unread) {
        if world != self.world {
            return;
        }
        self.perf.busy += u64::from(why == Unread::Busy);
        self.change(patch_key(asked), |patch| {
            if !patch.is(asked) {
                return;
            }
            let building = Request { step: asked.lod_step, stage: Stage::Building };
            if let Some(request) = patch.request.as_mut().filter(|request| **request == building) {
                request.stage = if why == Unread::Busy { Stage::Waiting } else { Stage::Behind };
            }
        });
    }

    // A job of `world` built `mesh`: it is its patch's, for now or a later step, or nobody's.
    fn finish(&mut self, world: u64, mesh: CachedWaterPatchMesh) {
        if world != self.world {
            return;
        }
        self.change(patch_key(&mesh.key), |patch| {
            let step = mesh.key.lod_step;
            if !patch.is(&mesh.key) {
                return;
            }
            if patch.mesh(step).is_none() {
                patch.meshes.push(Arc::new(mesh));
            }
            if let Some(request) = patch.request.as_mut().filter(|request| request.step == step) {
                request.stage = Stage::Ready;
            }
        });
    }

    /// The built meshes of `cause` that wait for their upload, nearest first, into `out`.
    /// `O(requests log requests)`, nothing without one.
    pub(crate) fn ready(
        &mut self,
        cause: MeshCause,
        distance: &dyn Fn(PatchKey) -> f64,
        out: &mut Vec<ReadyMesh>,
    ) {
        out.clear();
        self.sort_requests(Stage::Ready, Some(cause), distance);
        out.extend(self.order.iter().filter_map(|&(_, _, key)| {
            let patch = &self.patches[&key];
            let mesh = patch.mesh(patch.request?.step)?;
            let upload_bytes = if mesh.is_full_grid() { 0 } else { mesh.bytes() as usize };
            Some(ReadyMesh { key, upload_bytes })
        }));
    }

    /// `key`'s node takes the built mesh its request waits for. None when there is none.
    pub(crate) fn take(&mut self, key: PatchKey) -> Option<TakenMesh> {
        self.change(key, |patch| {
            let request = patch.request.filter(|request| request.stage == Stage::Ready)?;
            let mesh = Arc::clone(patch.mesh(request.step)?);
            let first = patch.state() == WaterState::Empty;
            patch.held = Some(Held {
                step: request.step,
                cover: patch.cover,
                signature: patch.signature,
                bytes: mesh.bytes(),
            });
            patch.kept = !patch.shown;
            Some(TakenMesh { mesh, first })
        })?
    }

    /// A mesh of `cause` was uploaded in `us` microseconds.
    pub(crate) fn note_upload(&mut self, cause: MeshCause, us: f64) {
        self.perf.uploaded[cause as usize] += 1;
        self.perf.upload_us += us;
        self.perf.upload_max_us = self.perf.upload_max_us.max(us);
    }

    /// The news of the patches' water since the last call, in the order they came, moved to the end
    /// of `out`.
    pub(crate) fn take_news(&mut self, out: &mut Vec<(PatchKey, WaterState)>) {
        out.append(&mut self.news);
    }

    /// The bytes of the meshes the nodes hold: the patches' own, and those of the kept cause.
    pub(crate) fn bytes(&self) -> [u64; 2] {
        self.totals.bytes
    }

    /// Whether a shown patch waits for a mesh.
    pub(in crate::nodes::simulation_node) fn view_waits(&self) -> bool {
        self.totals.requests[..MeshCause::Kept as usize].iter().flatten().any(|&count| count > 0)
    }

    /// Starts over with no patch built. A job that still runs changes nothing.
    pub(crate) fn reset(&mut self) {
        *self = Self { world: self.world + 1, ..Self::default() };
    }

    /// The world is gone: what was built of it goes, and what its jobs still build. The patches are
    /// the scripts' until they start over.
    pub(in crate::nodes::simulation_node) fn world_gone(&mut self) {
        self.world += 1;
        for key in self.patches.keys().copied().collect::<Vec<_>>() {
            self.change(key, |patch| {
                patch.meshes.clear();
                if let Some(request) = patch.request.as_mut() {
                    request.stage = Stage::Waiting;
                }
            });
        }
    }
}

fn patch_key(key: &WaterPatchMeshCacheKey) -> PatchKey {
    [key.patch_x as i32, key.patch_z as i32]
}

/// The key of the mesh of patch `(x, z)` at `step` as `core` is now, with the depths it is built
/// from: its terrain payload generation, which every road or site change that could drop one of its
/// cells bumps (`docs/terrain.md` T32 (a)), and its depths' signature. None outside the map, and
/// until the roadbed is current.
pub(in crate::nodes::simulation_node) fn current_mesh_key(
    core: &SimCore,
    (x, z): (usize, usize),
    step: usize,
) -> Option<(WaterPatchMeshCacheKey, WaterPatchSnapshot)> {
    if !core.transit_network.roadbed.is_current() {
        return None;
    }
    let patch = core.watermap.visible_patch_snapshot(x, z)?;
    let key = WaterPatchMeshCacheKey {
        patch_x: x,
        patch_z: z,
        lod_step: step,
        cover_generation: core.terrain_payload_generation_for_patch(x, z),
        depth_signature: water_patch_depth_signature(&patch),
    };
    Some((key, patch))
}

/// Reads what the mesh `asked` is built from, under the core's lock: the depths, and the cells the
/// roads and sites drop, so that the build off it reads no core.
pub(in crate::nodes::simulation_node) fn read_mesh_sources(
    core: &mut SimCore,
    asked: WaterPatchMeshCacheKey,
) -> Result<WaterPatchMeshBuildInput, Unread> {
    if !core.transit_network.roadbed.is_current() {
        return Err(Unread::Busy);
    }
    let (key, patch) = current_mesh_key(core, (asked.patch_x, asked.patch_z), asked.lod_step)
        .filter(|(key, _)| *key == asked)
        .ok_or(Unread::Behind)?;
    core.prepare_site_queries();
    let dropped = core.water_cells_under_roads_and_pads(&patch, key.lod_step);
    Ok(WaterPatchMeshBuildInput { key, patch, dropped })
}

/// The handle on the book and its jobs: the simulation node and the streaming node each hold one.
#[derive(Clone)]
pub(crate) struct WaterMeshes {
    core: Arc<Mutex<SimCore>>,
    async_jobs: Arc<async_jobs::AsyncJobs>,
    book: Arc<Mutex<MeshBook>>,
}

impl SimulationNode {
    /// The water meshes' handle, for the streaming node.
    pub(crate) fn water_meshes(&self) -> WaterMeshes {
        self.water_meshes.clone()
    }
}

impl WaterMeshes {
    pub(in crate::nodes::simulation_node) fn new(
        core: Arc<Mutex<SimCore>>,
        async_jobs: Arc<async_jobs::AsyncJobs>,
    ) -> Self {
        Self { core, async_jobs, book: Default::default() }
    }

    /// The book. Hold it over no script call and no other lock.
    pub(crate) fn lock(&self) -> std::sync::MutexGuard<'_, MeshBook> {
        self.book.lock().expect("water mesh book poisoned")
    }

    /// Once a frame: gives the requests that wait to one background job, by [`MeshCause`], then
    /// nearest first by `distance`, within the bounds of meshes out at once (the larger ones with the
    /// patch grid `preload` gives during a load's preload).
    pub(crate) fn start(&self, preload: Option<&PatchGrid>, distance: &dyn Fn(PatchKey) -> f64) {
        let mut book = self.lock();
        let started = book.start(preload, distance);
        let world = book.world;
        drop(book);
        if started.is_empty() {
            return;
        }
        let meshes = self.clone();
        self.async_jobs.spawn(move || {
            let (mut inputs, mut unread) = (Vec::with_capacity(started.len()), Vec::new());
            hold_by_hold(&meshes.core, &started, |core, &asked| {
                match core.map_or(Err(Unread::Busy), |core| read_mesh_sources(core, asked)) {
                    Ok(input) => inputs.push(input),
                    Err(why) => unread.push((asked, why)),
                }
            });
            // Before the builds: what found the core busy is asked again in the next frame.
            let mut book = meshes.lock();
            for (asked, why) in unread {
                book.unread(world, &asked, why);
            }
            drop(book);
            let built = SimCore::build_water_patch_mesh_cache_entries(inputs);
            let mut book = meshes.lock();
            for mesh in built {
                book.finish(world, mesh);
            }
        });
    }
}

#[godot_api(secondary)]
impl SimulationNode {
    /// `water.gd` drew a payload on the built patch `key`: its `cover_generation`, its
    /// `depth_signature`, and whether it has water. Returns whether the node's mesh goes now: the
    /// patch is dry, or hidden with a mesh of another cover or depth. `O(1)`.
    #[func]
    pub fn water_patch_drawn(&self, key: Vector2i, cover: i64, signature: i64, wet: bool) -> bool {
        self.water_meshes.lock().drawn([key.x, key.y], cover as u64, signature as u64, wet)
    }

    /// Whether a shown water patch waits for a mesh; one the kept meshes asked for is not waited for.
    #[func]
    pub fn has_pending_water_meshes(&self) -> bool {
        self.water_meshes.lock().view_waits()
    }

    /// The built patch `key`'s water: 0 dry, 1 its node holds a mesh of its cover and depth (at any
    /// step), 2 it holds none; -1 not built.
    #[func]
    pub fn get_water_patch_state(&self, key: Vector2i) -> i64 {
        let state = self.water_meshes.lock().built([key.x, key.y]);
        state.map_or(-1, |state| i64::from(state.code()))
    }

    /// The built patch `key`'s record, for the checks and the benchmark: `state` (as
    /// `get_water_patch_state`), `shown`, `step`, `held_step` (0: its node holds no mesh), `kept`,
    /// `bytes`, and `requested_step` (0: none). Empty for a patch not built.
    #[func]
    pub fn get_water_patch_mesh(&self, key: Vector2i) -> VarDictionary {
        let mut out = VarDictionary::new();
        let book = self.water_meshes.lock();
        let Some(patch) = book.patches.get(&[key.x, key.y]) else {
            return out;
        };
        out.set("state", i64::from(patch.state().code()));
        out.set("shown", patch.shown);
        out.set("step", patch.step as i64);
        out.set("held_step", patch.held.map_or(0, |held| held.step) as i64);
        out.set("kept", patch.kept);
        out.set("bytes", patch.held.map_or(0, |held| held.bytes) as i64);
        out.set("requested_step", patch.request.map_or(0, |request| request.step) as i64);
        out
    }

    /// The water meshes' counts: the requests `mesh_waiting` for a job, `mesh_building`, `mesh_ready`
    /// for their upload and `mesh_behind` (they wait for their patch's next payload), each also as
    /// `mesh_kept_...` for those the kept meshes asked for, which the first four leave out; the
    /// `mesh_records` of built patches, and the bytes their nodes hold, `mesh_bytes` and
    /// `kept_mesh_bytes`.
    #[func]
    pub fn get_water_mesh_counts(&self) -> VarDictionary {
        let mut out = VarDictionary::new();
        let book = self.water_meshes.lock();
        set_mesh_counts(&mut out, &book);
        out
    }

    /// The perf channel's record of the water meshes since the last call: the counts
    /// (`get_water_mesh_counts`), the meshes given to a job and uploaded by cause
    /// (`mesh_<cause>_submitted_count`, `mesh_<cause>_applied_count`), the uploads' time, the
    /// requests a busy core handed back and the patches shown with their mesh.
    #[func]
    pub fn take_water_mesh_perf(&self) -> VarDictionary {
        let mut out = VarDictionary::new();
        let mut book = self.water_meshes.lock();
        set_mesh_counts(&mut out, &book);
        let perf = std::mem::take(&mut book.perf);
        for (at, cause) in ["hole", "upgrade", "kept"].into_iter().enumerate() {
            out.set(format!("mesh_{cause}_submitted_count"), perf.started[at] as i64);
            out.set(format!("mesh_{cause}_applied_count"), perf.uploaded[at] as i64);
        }
        out.set("mesh_upload_us", perf.upload_us);
        out.set("mesh_upload_max_us", perf.upload_max_us);
        out.set("mesh_core_busy_count", perf.busy as i64);
        out.set("mesh_reshow_kept_count", perf.shown_with_mesh as i64);
        out
    }
}

fn set_mesh_counts(out: &mut VarDictionary, book: &MeshBook) {
    let requests = &book.totals.requests;
    for (at, stage) in ["waiting", "building", "ready", "behind"].into_iter().enumerate() {
        out.set(format!("mesh_{stage}"), (requests[0][at] + requests[1][at]) as i64);
        out.set(format!("mesh_kept_{stage}"), requests[2][at] as i64);
    }
    let [own, kept] = book.bytes();
    out.set("mesh_records", book.patches.len() as i64);
    out.set("mesh_bytes", own as i64);
    out.set("kept_mesh_bytes", kept as i64);
}

#[cfg(test)]
mod tests;
