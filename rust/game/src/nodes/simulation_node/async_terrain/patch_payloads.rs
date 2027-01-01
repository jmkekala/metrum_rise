// SPDX-License-Identifier: GPL-3.0-or-later

//! What the terrain's and the water's patches are drawn from, built by jobs on the background pool:
//! the two payloads, the one request and the one worker for both, and a frame's news for the
//! streaming core (`RENDER-51`, `RENDER-58`, `docs/terrain.md` "Streaming core").
//!
//! [`PatchPayloads`] is a handle: the simulation node and the streaming node each hold one. Nothing
//! here waits for the simulation core: a worker or a frame that finds it busy tries again.

use super::super::*;
use super::payload_jobs::{PatchAt, PatchPayload, PayloadJobs, PayloadRequest};
use crate::nodes::sim::render::stream::layers::backdrop::BackdropShared;
use crate::nodes::sim::render::stream::layers::terrain::{PatchKey, PatchStream, Payload};
use crate::simulation::terrain::TerrainPatchSnapshot;
use vegetation_api::PatchLandCover;
use visual_batch::VisualBatches;

/// A terrain patch's heights, shading masks and land cover, at the patch's payload generation.
pub(in crate::nodes::simulation_node) struct TerrainPatchPayload {
    pub(in crate::nodes::simulation_node) request: PayloadRequest<u64>,
    pub(in crate::nodes::simulation_node) patch: TerrainPatchSnapshot,
    pub(in crate::nodes::simulation_node) height_bytes: Vec<u8>,
    pub(in crate::nodes::simulation_node) mask_bytes: Vec<u8>,
    /// The highest of the heights: a lake's mirror draws no ground that lies all under the lake
    /// (`RENDER-164`).
    pub(in crate::nodes::simulation_node) highest_m: f32,
    /// `None` when its inputs could not be taken with the heights (`RENDER-32-M`).
    pub(in crate::nodes::simulation_node) land_cover: Option<PatchLandCover>,
}

/// A water patch's depths, at the water's source generation and the road surface's.
pub(in crate::nodes::simulation_node) struct WaterPatchPayload {
    pub(in crate::nodes::simulation_node) request: PayloadRequest<WaterGeneration>,
    pub(in crate::nodes::simulation_node) patch: WaterPatchSnapshot,
    pub(in crate::nodes::simulation_node) depth_bytes: Vec<u8>,
}

/// What a water payload is of: the water's generation, the road meshes', and the patch's terrain
/// payload generation, which keys its mesh (`WaterPatchMeshCacheKey::cover_generation`): a site or a
/// brush moves it alone.
pub(in crate::nodes::simulation_node) type WaterGeneration = (u64, u64, u64);

impl PatchPayload for TerrainPatchPayload {
    type Generation = u64;
    fn request(&self) -> PayloadRequest<u64> {
        self.request
    }
}

impl PatchPayload for WaterPatchPayload {
    type Generation = WaterGeneration;
    fn request(&self) -> PayloadRequest<WaterGeneration> {
        self.request
    }
}

/// Why a request gave no payload: a state that passes (a stale generation, a roadbed not current),
/// asked again; or a fault, never asked again (`TERRAIN-07-D` round 4: a refusal asked again every
/// frame hid a render defect).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::nodes::simulation_node) enum PayloadDeferral {
    Retry,
    Refused(&'static str),
}

/// A payload built from the simulation core: what differs between the terrain's and the water's.
pub(in crate::nodes::simulation_node) trait CorePayload: PatchPayload<Generation: Send> + Send + Sized + 'static {
    /// The layer's name in the log.
    const LAYER: &'static str;
    /// The layer's jobs.
    fn jobs(of: &PatchPayloads) -> &Arc<Mutex<PayloadJobs<Self>>>;
    /// The generation the patch `at` is published at.
    fn generation(snapshot: &RenderSnapshot, at: PatchAt) -> Self::Generation;
    /// Reads the payload's sources, under the core's lock.
    fn build(
        core: &mut SimCore,
        request: PayloadRequest<Self::Generation>,
    ) -> Result<Self, PayloadDeferral>;
    /// Finishes the payload off the lock.
    fn bake(&mut self) {}
    /// The land cover it carries, for the backdrop (`TERRAIN-41` D1).
    fn land_cover(&self) -> Option<&PatchLandCover> {
        None
    }
}

impl CorePayload for TerrainPatchPayload {
    const LAYER: &'static str = "terrain";

    fn jobs(of: &PatchPayloads) -> &Arc<Mutex<PayloadJobs<Self>>> {
        &of.terrain
    }

    fn generation(snapshot: &RenderSnapshot, (x, z): PatchAt) -> u64 {
        snapshot.terrain_payload_generation_for_patch(x, z)
    }

    fn build(core: &mut SimCore, request: PayloadRequest<u64>) -> Result<Self, PayloadDeferral> {
        let (x, z) = request.at;
        if core.terrain_payload_generation_for_patch(x, z) != request.generation {
            return Err(PayloadDeferral::Retry);
        }
        let patch = (core.heightmap.source_patch_snapshot(x, z))
            .ok_or(PayloadDeferral::Refused("patch_outside_world"))?;
        Ok(Self {
            request,
            height_bytes: SimulationNode::f32_bytes_vec(&patch.height_data),
            patch,
            mask_bytes: Vec::new(),
            highest_m: f32::INFINITY,
            land_cover: PatchLandCover::take(core, Vector2i::new(x as i32, z as i32)),
        })
    }

    fn bake(&mut self) {
        self.mask_bytes = self.patch.shading_mask_bytes();
        self.highest_m = (self.patch.height_data.iter().copied()).fold(f32::NEG_INFINITY, f32::max);
        if let Some(land_cover) = self.land_cover.as_mut() {
            land_cover.bake();
        }
    }

    fn land_cover(&self) -> Option<&PatchLandCover> {
        self.land_cover.as_ref()
    }
}

impl CorePayload for WaterPatchPayload {
    const LAYER: &'static str = "water";

    fn jobs(of: &PatchPayloads) -> &Arc<Mutex<PayloadJobs<Self>>> {
        &of.water
    }

    fn generation(snapshot: &RenderSnapshot, (x, z): PatchAt) -> WaterGeneration {
        let cover = snapshot.terrain_payload_generation_for_patch(x, z);
        (snapshot.water_payload_generation, snapshot.network_generation, cover)
    }

    fn build(
        core: &mut SimCore,
        request: PayloadRequest<WaterGeneration>,
    ) -> Result<Self, PayloadDeferral> {
        let (x, z) = request.at;
        let cover = core.terrain_payload_generation_for_patch(x, z);
        let generation =
            (core.watermap.render_generation(), core.cached_road_mesh_generation, cover);
        if generation != request.generation || !core.transit_network.roadbed.is_current() {
            return Err(PayloadDeferral::Retry);
        }
        let patch = (core.watermap.visible_patch_snapshot(x, z))
            .ok_or(PayloadDeferral::Refused("patch_outside_world"))?;
        Ok(Self {
            request,
            depth_bytes: SimulationNode::f32_bytes_vec(&patch.depth_data),
            patch,
        })
    }
}

/// A request that gave no payload, with the reason.
type Ended<P> = (PayloadRequest<<P as PatchPayload>::Generation>, PayloadDeferral);

/// The most patches whose sources are read in one hold of the core: a map-wide edit asks for all of
/// its patches at once, and the simulation must get the core in between.
const SOURCES_PER_HOLD: usize = 32;

/// Runs `each` on `items`, [`SOURCES_PER_HOLD`] in one hold of the core, without waiting for it: a
/// worker that did could deadlock with the core's owner, who waits for the pool. Items that find it
/// busy get none.
pub(in crate::nodes::simulation_node) fn hold_by_hold<T>(
    core: &Mutex<SimCore>,
    items: &[T],
    mut each: impl FnMut(Option<&mut SimCore>, &T),
) {
    for items in items.chunks(SOURCES_PER_HOLD) {
        let mut core = SimulationNode::try_lock_shared_core(core);
        for item in items {
            each(core.as_deref_mut(), item);
        }
    }
}

/// Reads the sources of `requests`, [`hold_by_hold`]. What finds the core busy is a retry.
pub(in crate::nodes::simulation_node) fn build_sources<P: CorePayload>(
    core: &Mutex<SimCore>,
    requests: Vec<PayloadRequest<P::Generation>>,
) -> (Vec<P>, Vec<Ended<P>>) {
    let (mut built, mut ended) = (Vec::with_capacity(requests.len()), Vec::new());
    hold_by_hold(core, &requests, |core, &request| {
        match core.map_or(Err(PayloadDeferral::Retry), |core| P::build(core, request)) {
            Ok(payload) => built.push(payload),
            Err(why) => ended.push((request, why)),
        }
    });
    (built, ended)
}

/// What a request, a take and a frame's news need: the core and what it publishes, the pool, and the
/// terrain's and the water's jobs.
#[derive(Clone)]
pub(crate) struct PatchPayloads {
    pub(in crate::nodes::simulation_node) core: Arc<Mutex<SimCore>>,
    pub(in crate::nodes::simulation_node) snapshot: Arc<RwLock<RenderSnapshot>>,
    road_tool: Arc<RoadToolShared>,
    backdrop: Arc<BackdropShared>,
    async_jobs: Arc<async_jobs::AsyncJobs>,
    // What the scripts draw of an edit (`RENDER-51` step 2); only the main thread locks it.
    visual: Arc<Mutex<VisualBatches>>,
    terrain: Arc<Mutex<PayloadJobs<TerrainPatchPayload>>>,
    water: Arc<Mutex<PayloadJobs<WaterPatchPayload>>>,
    // Terrain payloads arrived, and the road tool's terrain inputs did not follow yet.
    road_inputs_due: bool,
    // A frame's news (reused storage).
    news: Vec<(PatchAt, Payload)>,
}

impl SimulationNode {
    /// The patch payloads' handle, for the streaming node.
    pub(crate) fn patch_payloads(&self) -> PatchPayloads {
        self.patch_payloads.clone()
    }
}

impl PatchPayloads {
    pub(in crate::nodes::simulation_node) fn new(
        core: Arc<Mutex<SimCore>>,
        snapshot: Arc<RwLock<RenderSnapshot>>,
        road_tool: Arc<RoadToolShared>,
        backdrop: Arc<BackdropShared>,
        async_jobs: Arc<async_jobs::AsyncJobs>,
    ) -> Self {
        Self {
            core,
            snapshot,
            road_tool,
            backdrop,
            async_jobs,
            visual: Default::default(),
            terrain: Default::default(),
            water: Default::default(),
            road_inputs_due: false,
            news: Vec::new(),
        }
    }

    /// The jobs of one layer.
    pub(in crate::nodes::simulation_node) fn lock<P: CorePayload>(
        &self,
    ) -> std::sync::MutexGuard<'_, PayloadJobs<P>> {
        P::jobs(self).lock().expect("patch payload jobs poisoned")
    }

    pub(in crate::nodes::simulation_node) fn visual(
        &self,
    ) -> std::sync::MutexGuard<'_, VisualBatches> {
        self.visual.lock().expect("visual batches poisoned")
    }

    /// Asks for the terrain payloads of `keys` (flat x, z pairs); `ahead` when nothing drawn waits.
    pub(crate) fn request_terrain(&self, keys: &[i32], ahead: bool) {
        self.request::<TerrainPatchPayload>(pairs(keys), ahead);
    }

    /// Asks for the water payloads of `keys`, as [`Self::request_terrain`].
    pub(crate) fn request_water(&self, keys: &[i32], ahead: bool) {
        self.request::<WaterPatchPayload>(pairs(keys), ahead);
    }

    // Asks for the payloads at their published generations, and starts one job for those no job
    // builds yet. `O(keys)`.
    fn request<P: CorePayload>(&self, keys: impl IntoIterator<Item = PatchAt>, ahead: bool) {
        let requests: Vec<_> = {
            let snapshot = self.snapshot.read().unwrap();
            let mut jobs = self.lock::<P>();
            keys.into_iter()
                .filter_map(|at| jobs.ask(at, P::generation(&snapshot, at), ahead))
                .collect()
        };
        if requests.is_empty() {
            return;
        }
        let core = Arc::clone(&self.core);
        let jobs = Arc::clone(P::jobs(self));
        let backdrop = Arc::clone(&self.backdrop);
        let world = backdrop.world();
        let spawned = crate::debug::Channel::Perf.enabled().then(|| {
            self.lock::<P>().perf.spawned += 1;
            Instant::now()
        });
        self.async_jobs.spawn(move || {
            let locked = || jobs.lock().expect("patch payload jobs poisoned");
            let start = Instant::now();
            if spawned.is_some() {
                locked().perf.started += 1;
            }
            let (mut built, ended) = build_sources::<P>(&core, requests);
            let source = start.elapsed();
            built.par_iter_mut().for_each(P::bake);
            for payload in &built {
                if let Some(cover) = payload.land_cover() {
                    let (x, z) = payload.request().at;
                    let key = Vector2i::new(x as i32, z as i32);
                    async_backdrop::note_cover(&backdrop, world, key, cover);
                }
            }
            let run = start.elapsed();
            let mut jobs = locked();
            if let Some(spawned) = spawned {
                let us = |time: std::time::Duration| time.as_secs_f64() * 1e6;
                let perf = &mut jobs.perf;
                perf.finished += 1;
                perf.built += built.len() as u64;
                perf.retried += ended.len() as u64;
                perf.queue_us += us(start.duration_since(spawned));
                perf.source_us += us(source);
                perf.bake_us += us(run - source);
                perf.run_us += us(run);
                perf.run_max_us = perf.run_max_us.max(us(run));
            }
            for payload in built {
                jobs.finish(payload);
            }
            for (request, why) in ended {
                match why {
                    PayloadDeferral::Retry => {
                        jobs.fail(request, Payload::Dropped);
                    }
                    PayloadDeferral::Refused(reason) => {
                        // Once a patch: it is not built again.
                        if jobs.fail(request, Payload::Refused) {
                            crate::debug_log!(
                                "terrain",
                                "{} payload refused patch={:?} reason={reason}",
                                P::LAYER,
                                request.at,
                            );
                        }
                    }
                }
            }
        });
    }

    /// Takes the payload of `at` at its published generation, which must be `generation` if one is
    /// given. None yet: it is asked for. `O(1)`.
    pub(in crate::nodes::simulation_node) fn take<P: CorePayload>(
        &self,
        at: PatchAt,
        generation: Option<P::Generation>,
    ) -> Option<P> {
        let current = P::generation(&self.snapshot.read().unwrap(), at);
        if generation.is_some_and(|generation| generation != current) {
            return None;
        }
        let taken = self.lock::<P>().take(at, current);
        if taken.is_none() {
            self.request::<P>([at], false);
        }
        taken
    }

    /// The layer's payloads asked for by something drawn, all asked for, held, and refused.
    pub(in crate::nodes::simulation_node) fn counts<P: CorePayload>(&self) -> Vector4i {
        let jobs = self.lock::<P>();
        let [drawn, all] = jobs.asked_counts();
        Vector4i::new(drawn as i32, all as i32, jobs.held_count() as i32, jobs.refused_count() as i32)
    }

    /// Drops every job and payload in the same world (an undo or a bulldoze); each asker hears.
    pub(in crate::nodes::simulation_node) fn abandon(&self) {
        self.lock::<TerrainPatchPayload>().abandon();
        self.lock::<WaterPatchPayload>().abandon();
    }

    /// Drops everything, a waiting acknowledgement too: the world is gone.
    pub(in crate::nodes::simulation_node) fn clear(&self) {
        self.visual().clear();
        self.lock::<TerrainPatchPayload>().clear();
        self.lock::<WaterPatchPayload>().clear();
    }

    /// Once a frame on the main thread, before the patches' units: the news go to both layers, a
    /// refused water patch also to `water_refused`, and the backdrop hears of its sources as they are
    /// published (`TERRAIN-41` D1). Only when something waits for the core (`CODE-32`), and if it is
    /// free: what was drawn is acknowledged (`visual_batch.rs`), and the road tool gets the terrain
    /// inputs of the patches noted since its last publication (`ROAD-68-E`), so that the next
    /// preview reads them as the commit will. `O(asked + held + noted patches)`.
    pub(crate) fn frame(
        &mut self,
        terrain: &mut PatchStream,
        water: &mut PatchStream,
        mut water_refused: impl FnMut(PatchKey),
    ) {
        let mut news = std::mem::take(&mut self.news);
        self.hear::<TerrainPatchPayload>(terrain, &mut news);
        self.road_inputs_due |= news.iter().any(|&(_, news)| news == Payload::Ready);
        self.hear::<WaterPatchPayload>(water, &mut news);
        for &(at, _) in news.iter().filter(|(_, news)| *news == Payload::Refused) {
            water_refused(key(at));
        }
        self.news = news;
        if let Some(sources) = self.snapshot.read().unwrap().queries.sources {
            self.backdrop.publish_key(sources);
        }
        if !self.road_inputs_due && !self.visual().waits_for_core() {
            return;
        }
        let Some(mut core) = SimulationNode::try_lock_shared_core(&self.core) else {
            return;
        };
        self.visual().acknowledge(&mut core, &self.snapshot);
        if self.road_inputs_due && core.transit_network.roadbed.is_current() {
            self.road_inputs_due = false;
            if core.road_terrain_inputs.has_changes() {
                let inputs = core.refresh_road_terrain_inputs();
                drop(core);
                self.road_tool.publish_terrain_inputs(inputs);
            }
        }
    }

    fn hear<P: CorePayload>(&self, layer: &mut PatchStream, news: &mut Vec<(PatchAt, Payload)>) {
        let snapshot = self.snapshot.read().unwrap();
        hear(&mut self.lock::<P>(), |at| P::generation(&snapshot, at), layer, news);
    }
}

// Tells `layer` what became of the payloads since the last frame, and leaves it in `news`. A
// payload that went stale is dropped, to be asked again; one whose patch the layer no longer wants
// is forgotten, when the prewarm square moved or the payload arrives. `O(held)`, and
// `O(asked + held)` in a frame of either.
fn hear<P: PatchPayload>(
    jobs: &mut PayloadJobs<P>,
    current: impl Fn(PatchAt) -> P::Generation,
    layer: &mut PatchStream,
    news: &mut Vec<(PatchAt, Payload)>,
) {
    jobs.drop_stale(current);
    if layer.take_halo_moved() || jobs.has_news() {
        jobs.forget(|at| !layer.keeps_payload(key(at)));
    }
    news.clear();
    jobs.take_news(news);
    for &(at, news) in news.iter() {
        layer.payload(key(at), news);
    }
}

fn key((x, z): PatchAt) -> PatchKey {
    [x as i32, z as i32]
}

// The patches in flat (x, z) pairs; a negative one is left out.
fn pairs(keys: &[i32]) -> impl Iterator<Item = PatchAt> + '_ {
    (keys.as_chunks::<2>().0.iter())
        .filter_map(|&[x, z]| Some((usize::try_from(x).ok()?, usize::try_from(z).ok()?)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nodes::sim::render::stream::layers::terrain::{
        Activation, Limits, PatchExecutor, PatchGrid, Release, TERRAIN_COSTS,
    };
    use crate::nodes::sim::render::stream::schedule::{FrameBudget, MonotonicClock};
    use crate::simulation::parcels::hash::mix;
    use std::collections::BTreeMap;

    const SIDE: usize = 7;

    #[derive(Clone, Copy)]
    struct Built(PayloadRequest<u64>);

    impl PatchPayload for Built {
        type Generation = u64;
        fn request(&self) -> PayloadRequest<u64> {
            self.0
        }
    }

    // The scripts and the workers about the one list: the generations the patches are published
    // at, the jobs started and not ended, and the built patches with the generation they draw.
    struct World {
        jobs: PayloadJobs<Built>,
        running: Vec<PayloadRequest<u64>>,
        generations: [u64; SIDE * SIDE],
        built: BTreeMap<PatchAt, u64>,
        shown: std::collections::BTreeSet<PatchAt>,
    }

    fn at(key: PatchKey) -> PatchAt {
        (key[0] as usize, key[1] as usize)
    }

    impl World {
        fn generation(&self, (x, z): PatchAt) -> u64 {
            self.generations[z * SIDE + x]
        }

        fn ask(&mut self, at: PatchAt, ahead: bool) {
            self.running.extend(self.jobs.ask(at, self.generation(at), ahead));
        }

        fn take(&mut self, at: PatchAt) -> Option<u64> {
            let taken = self.jobs.take(at, self.generation(at));
            if taken.is_none() {
                self.ask(at, false);
            }
            taken.map(|payload| payload.0.generation)
        }

        fn build(&mut self, at: PatchAt) -> bool {
            if !self.built.contains_key(&at)
                && let Some(generation) = self.take(at)
            {
                self.built.insert(at, generation);
            }
            self.built.contains_key(&at)
        }

        // `terrain.gd`'s edit commit: the drawn patches that changed take their new payloads, a
        // hidden one is released. The script keeps what it took until the batch is whole; here each
        // is drawn at once, as only the payloads' way matters.
        fn commit(&mut self, layer: &mut PatchStream) {
            let dirty: Vec<PatchAt> = (self.built.iter())
                .filter(|&(&at, &generation)| generation != self.generation(at))
                .map(|(&at, _)| at)
                .collect();
            for &at in &dirty {
                if !self.shown.contains(&at) {
                    self.built.remove(&at);
                    layer.patch_removed(key(at));
                } else if let Some(generation) = self.take(at) {
                    self.built.insert(at, generation);
                }
            }
        }
    }

    impl PatchExecutor for World {
        fn request(&mut self, keys: &[i32], prewarm: bool) {
            for at in pairs(keys).collect::<Vec<_>>() {
                self.ask(at, prewarm);
            }
        }
        fn activate(&mut self, key: PatchKey, _step: u8) -> (Activation, i64) {
            if !self.build(at(key)) {
                return (Activation::NotReady, -1);
            }
            self.shown.insert(at(key));
            (Activation::Done, 0)
        }
        fn deactivate(&mut self, key: PatchKey) {
            self.shown.remove(&at(key));
        }
        fn build(&mut self, key: PatchKey, _step: u8) -> Option<i64> {
            self.build(at(key)).then_some(0)
        }
        fn set_lod(&mut self, _key: PatchKey, _step: u8) {}
        fn release(&mut self, _key: PatchKey) -> Release {
            unreachable!("no budget, no release")
        }
    }

    fn frame(world: &mut World, layer: &mut PatchStream) {
        let generations = world.generations;
        let current = |(x, z): PatchAt| generations[z * SIDE + x];
        hear(&mut world.jobs, current, layer, &mut Vec::new());
        world.commit(layer);
        let mut budget = FrameBudget::new(f64::INFINITY);
        let clock = MonotonicClock::default();
        layer.frame(None, 0.016, &mut budget, &clock, false, &|_| true, world);
    }

    // Edits, undos, moved squares, and jobs that end late or for nothing, in any order: once they
    // stop, every wanted patch is drawn at its own generation and nothing is asked for or held.
    // A patch that waited for a payload nobody brings would stay a hole (`TERRAIN-35`).
    #[test]
    fn no_wanted_patch_waits_for_nothing() {
        for seed in 0..300_u64 {
            let mut world = World {
                jobs: PayloadJobs::default(),
                running: Vec::new(),
                generations: [1; SIDE * SIDE],
                built: BTreeMap::new(),
                shown: Default::default(),
            };
            let mut layer = PatchStream::new(Limits { requests: 5, halo: 1 }, TERRAIN_COSTS);
            layer.reset(Some(PatchGrid {
                cols: SIDE as i32,
                rows: SIDE as i32,
                interval: 64,
                cell: 8.0,
                world: [SIDE as f32 * 512.0; 2],
            }));
            layer.set_square([0, 0, 2, 2]);
            for step in 0..150_u64 {
                let roll = mix(seed << 32 | step);
                let pick = |shift: u32, of: usize| (roll >> shift) as usize % of;
                match roll % 8 {
                    0..=2 => frame(&mut world, &mut layer),
                    3..=5 if !world.running.is_empty() => {
                        let request = world.running.remove(pick(8, world.running.len()));
                        // A worker reads the patch as it is now: another generation is a retry.
                        if request.generation == world.generation(request.at) && roll % 8 != 5 {
                            world.jobs.finish(Built(request));
                        } else {
                            world.jobs.fail(request, Payload::Dropped);
                        }
                    }
                    6 => {
                        for _ in 0..pick(8, 4) + 1 {
                            world.generations[pick(16, SIDE * SIDE)] += 1;
                        }
                    }
                    7 if pick(8, 4) == 0 => world.jobs.abandon(),
                    7 => {
                        let [x, z] = [pick(16, SIDE - 2) as i32, pick(24, SIDE - 2) as i32];
                        layer.set_square([x, z, x + 2, z + 2]);
                    }
                    _ => {}
                }
            }
            for _ in 0..60 {
                for request in std::mem::take(&mut world.running) {
                    if request.generation == world.generation(request.at) {
                        world.jobs.finish(Built(request));
                    } else {
                        world.jobs.fail(request, Payload::Dropped);
                    }
                }
                frame(&mut world, &mut layer);
            }
            assert!(!layer.has_pending_work(), "seed {seed}: a patch is still missing");
            let square = layer.square().unwrap();
            assert_eq!(world.shown.len(), 9, "seed {seed}");
            for &(x, z) in &world.shown {
                assert!((square[0]..=square[2]).contains(&(x as i32)) && (square[1]..=square[3]).contains(&(z as i32)));
                assert_eq!(world.built[&(x, z)], world.generation((x, z)), "seed {seed}");
            }
            assert_eq!(layer.fill_left(), 0, "seed {seed}: the prewarm square is built");
            assert_eq!(
                (world.jobs.asked_counts(), world.jobs.held_count()),
                ([0, 0], 0),
                "seed {seed}: nothing is left behind"
            );
        }
    }
}
